import { afterEach, describe, expect, it, vi } from 'vitest'
import { applyStateEvent, type Snapshot, subscribe } from './state'
import { type FakeHive, fakeHive, recorded } from './testing'

let server: FakeHive | undefined
afterEach(async () => {
  vi.useRealTimers()
  await server?.close()
})

const worker = { pid: 7, instance: '8080', model: 'org/repo' }

describe('applyStateEvent', () => {
  it('lists the machines of the queen, with the workers each reported', () => {
    let state: Snapshot = { machines: [] }
    state = applyStateEvent(state, { type: 'queen', hive_ids: ['mac', 'gpu'] })
    state = applyStateEvent(state, { type: 'hive_telemetry', hive_id: 'gpu', workers: [worker] })
    state = applyStateEvent(state, { type: 'queen', hive_ids: ['mac', 'gpu'] })
    expect(state.machines).toEqual([
      { id: 'gpu', workers: [worker] },
      { id: 'mac', workers: [] },
    ])
    state = applyStateEvent(state, { type: 'queen', hive_ids: ['mac'] })
    expect(state.machines).toEqual([{ id: 'mac', workers: [] }])
  })

  it('keeps the machines in the same order, whichever event came last', () => {
    const queen = { type: 'queen' as const, hive_ids: ['gpu', 'Workstation'] }
    const listed = applyStateEvent({ machines: [] }, queen)
    const reported = applyStateEvent(listed, { type: 'hive_telemetry', hive_id: 'gpu', workers: [worker] })
    const ids = [listed, reported, applyStateEvent(reported, queen)].map((state) => state.machines.map((m) => m.id))
    expect(ids).toEqual([ids[0], ids[0], ids[0]])
  })
})

describe('subscribe', () => {
  it('reads what a 0.1.1 hive sends, reports a loss and connects again', async () => {
    server = await fakeHive((res) => {
      res.write(recorded('heartbeats'))
      if (server?.requests.length === 1) setTimeout(() => res.destroy(), 20)
    })
    const snapshots: Snapshot[] = []
    const connected: boolean[] = []
    const stop = subscribe(
      server.url,
      (snapshot) => snapshots.push(snapshot),
      (now) => connected.at(-1) !== now && connected.push(now),
    )
    await vi.waitFor(() => expect(connected).toEqual([true, false, true]), 4000)
    expect(snapshots[0]).toEqual({ machines: [{ id: 'workstation', workers: [] }] })
    stop()
  })

  it('is not connected after 30 s without a byte', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    server = await fakeHive((res) => void res.write(recorded('heartbeats')))
    const connected: boolean[] = []
    const stop = subscribe(
      server.url,
      () => {},
      (now) => connected.push(now),
    )
    await vi.waitFor(() => expect(connected.at(-1)).toBe(true))
    await vi.advanceTimersByTimeAsync(30_000)
    await vi.waitFor(() => expect(connected.at(-1)).toBe(false))
    stop()
  })

  it('stops for good', async () => {
    server = await fakeHive((res) => void res.write(recorded('heartbeats')))
    let calls = 0
    const stop = subscribe(
      server.url,
      () => calls++,
      () => {},
    )
    await vi.waitFor(() => expect(calls).toBeGreaterThan(0))
    stop()
    const before = calls
    await new Promise((resolve) => setTimeout(resolve, 50))
    expect([calls, server.requests.length]).toEqual([before, 1])
  })
})

import { afterEach, describe, expect, it, vi } from 'vitest'
import { applyStateEvent, type Snapshot, signInToQueen, subscribe } from './state'
import { eventStream, type FakeHive, fakeHive, fixture } from './testing'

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

const HEARTBEAT = eventStream(fixture('heartbeat'))

describe('subscribe', () => {
  it('reads what a hive sends, reports a loss and connects again', async () => {
    server = await fakeHive((res) => {
      res.write(HEARTBEAT)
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
    const { hive_id, workers } = fixture<{ hive_id: string; workers: unknown[] }>('heartbeat')
    expect(snapshots[0]).toEqual({ machines: [{ id: hive_id, workers }] })
    stop()
  })

  it('is not connected after 30 s without a byte', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    server = await fakeHive((res) => void res.write(HEARTBEAT))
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

  it('tells that a token is needed, and connects once there is one', async () => {
    const stored: Record<string, string> = {}
    vi.stubGlobal('window', {
      localStorage: {
        getItem: (key: string) => stored[key] ?? null,
        setItem: (key: string, value: string) => Object.assign(stored, { [key]: value }),
      },
    })
    server = await fakeHive((res, req) => {
      if (req.headers.authorization !== 'Bearer key') return void res.writeHead(401).end('{"error":"token_required"}')
      if (req.url === '/v1/models') return void res.end('{"data":[]}')
      res.write(HEARTBEAT)
    })
    const seen: string[] = []
    const stop = subscribe(
      server.url,
      () => {},
      (now, refused) => seen.at(-1) !== `${now} ${refused}` && seen.push(`${now} ${refused}`),
    )
    await vi.waitFor(() => expect(seen).toEqual(['false true']))
    await expect(signInToQueen(server.url, 'wrong')).rejects.toThrow('not the key')
    expect(stored).toEqual({})
    await signInToQueen(server.url, 'key')
    await vi.waitFor(() => expect(seen).toEqual(['false true', 'true false']), 4000)
    stop()
    vi.unstubAllGlobals()
  })

  it('stops for good', async () => {
    server = await fakeHive((res) => void res.write(HEARTBEAT))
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

import { afterEach, describe, expect, it, vi } from 'vitest'
import type { HiveSnapshot, WorkerList } from './generated'
import { PROTOCOL } from './generated'
import { needsPairing, OtherVersionError } from './http'
import { signInToQueen, subscribe, workerStatus } from './state'
import { eventStream, type FakeHive, fakeHive, fixture } from './testing'

let server: FakeHive | undefined
afterEach(async () => {
  vi.useRealTimers()
  await server?.close()
})

const STATE = eventStream(fixture('hive_state'))

it('says of a worker that it sleeps, or wakes up for a request', () => {
  const { workers } = fixture<WorkerList>('worker_list')
  const status = (active: number) =>
    workers.map((worker) => workerStatus(worker.asleep ? { ...worker, active } : worker))
  expect(status(0)).toEqual(['ready', 'asleep', 'starting', 'failed'])
  expect(status(1)).toEqual(['ready', 'waking up', 'starting', 'failed'])
})

describe('subscribe', () => {
  it('reads what a hive sends, reports a loss and connects again', async () => {
    server = await fakeHive((res) => {
      res.write(STATE)
      if (server?.requests.length === 1) setTimeout(() => res.destroy(), 20)
    })
    const snapshots: HiveSnapshot[] = []
    const connected: boolean[] = []
    const stop = subscribe(
      server.url,
      (snapshot: HiveSnapshot) => snapshots.push(snapshot),
      (now) => connected.at(-1) !== now && connected.push(now),
    )
    await vi.waitFor(() => expect(connected).toEqual([true, false, true]), 4000)
    expect(snapshots[0]).toEqual(fixture('hive_state'))
    expect(server.requests[0]).toContain('/v1/state/stream')
    stop()
  })

  it('is not connected after 30 s without a byte', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    server = await fakeHive((res) => void res.write(STATE))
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
      res.write(STATE)
    })
    const seen: string[] = []
    const stop = subscribe(
      server.url,
      () => {},
      (now, error) => {
        const state = `${now} ${needsPairing(error)}`
        if (seen.at(-1) !== state) seen.push(state)
      },
    )
    await vi.waitFor(() => expect(seen).toEqual(['false true']))
    await expect(signInToQueen(server.url, 'wrong')).rejects.toThrow('not the key')
    await expect(signInToQueen(server.url, '“key”')).rejects.toThrow('not the key')
    expect(stored).toEqual({})
    await signInToQueen(server.url, 'key')
    await vi.waitFor(() => expect(seen).toEqual(['false true', 'true false']), 4000)
    stop()
    vi.unstubAllGlobals()
  })

  it('tells that the program speaks another protocol, and reads nothing of it', async () => {
    server = await fakeHive((res) => void res.setHeader('x-rbee-protocol', PROTOCOL + 1).write(STATE))
    const snapshots: unknown[] = []
    const error = await new Promise((resolve) => {
      const stop = subscribe(
        (server as FakeHive).url,
        (snapshot) => snapshots.push(snapshot),
        (connected, error) => {
          stop()
          resolve(connected ? undefined : error)
        },
      )
    })
    expect(error).toBeInstanceOf(OtherVersionError)
    expect(snapshots).toEqual([])
  })

  it('waits without leaving a listener behind at each try', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    vi.stubGlobal('fetch', async () => {
      throw new TypeError('no connection')
    })
    const listeners = new Map<unknown, number>()
    const count = (by: number) =>
      function (this: AbortSignal, ...args: unknown[]) {
        listeners.set(this, (listeners.get(this) ?? 0) + by)
        const real = by > 0 ? EventTarget.prototype.addEventListener : EventTarget.prototype.removeEventListener
        real.apply(this, args as never)
      }
    vi.spyOn(AbortSignal.prototype, 'addEventListener').mockImplementation(count(1) as never)
    vi.spyOn(AbortSignal.prototype, 'removeEventListener').mockImplementation(count(-1) as never)
    let tries = 0
    const stop = subscribe(
      'http://gone:7835',
      () => {},
      () => tries++,
    )
    await vi.advanceTimersByTimeAsync(20_000)
    stop()
    vi.restoreAllMocks()
    vi.unstubAllGlobals()
    expect(tries).toBeGreaterThan(9)
    expect(Math.max(...listeners.values())).toBeLessThanOrEqual(1)
  })

  it('stops for good', async () => {
    server = await fakeHive((res) => void res.write(STATE))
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

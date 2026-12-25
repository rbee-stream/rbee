import { afterEach, describe, expect, it, vi } from 'vitest'
import type { HiveSnapshot } from './generated'
import { signInToQueen, subscribe } from './state'
import { eventStream, type FakeHive, fakeHive, fixture } from './testing'

let server: FakeHive | undefined
afterEach(async () => {
  vi.useRealTimers()
  await server?.close()
})

const STATE = eventStream(fixture('hive_state'))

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

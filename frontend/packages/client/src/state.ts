// The live state of a hive or a queen, from its /v1/state/stream.
import type { HiveSnapshot, QueenSnapshot, WorkerInfo } from './generated'
import { send, setHiveToken, throwIfRefused } from './http'
import { readEvents } from './sse'

const RETRY_MS = 2000

const pause = (ms: number, signal: AbortSignal) =>
  new Promise<void>((resolve) => {
    const end = () => {
      clearTimeout(timer)
      signal.removeEventListener('abort', end)
      resolve()
    }
    const timer = setTimeout(end, ms)
    signal.addEventListener('abort', end)
  })

/**
 * Follow the state of the hive or queen at `baseUrl` until the returned function is called, connecting again after a
 * loss. Each event is the whole state.
 * `onConnection(true)` means open and data seen within 30 s; the last snapshot stays valid as the last known state.
 * `error` is why it does not connect: a `LostConnectionError`, or what an answer says (see `needsPairing` and
 * `OtherVersionError`). There is none when the stream ended. It connects by itself once that is solved.
 */
export function subscribe<Snapshot extends HiveSnapshot | QueenSnapshot>(
  baseUrl: string,
  onSnapshot: (snapshot: Snapshot) => void,
  onConnection: (connected: boolean, error?: Error) => void,
): () => void {
  const stop = new AbortController()

  const follow = async () => {
    const connection = new AbortController()
    const close = () => connection.abort()
    stop.signal.addEventListener('abort', close)
    try {
      const res = await send(baseUrl, '/v1/state/stream', {}, 15_000, connection)
      await throwIfRefused(res, 'State request failed')
      if (!res.body) return
      for await (const data of readEvents(res.body)) {
        if (stop.signal.aborted) return
        onConnection(true)
        if (data !== null) onSnapshot(JSON.parse(data) as Snapshot)
      }
    } finally {
      connection.abort()
      stop.signal.removeEventListener('abort', close)
    }
  }

  const run = async () => {
    while (!stop.signal.aborted) {
      const error = await follow().catch((error: Error) => error)
      if (stop.signal.aborted) return
      onConnection(false, error ?? undefined)
      await pause(RETRY_MS, stop.signal)
    }
  }
  void run()

  return () => stop.abort()
}

/** What a worker does now, for people: as `rbee worker list` calls it */
export function workerStatus({ state, asleep, active }: WorkerInfo): string {
  if (state !== 'ready' || !asleep) return state
  return active > 0 ? 'waking up' : 'asleep'
}

/** Store the key of a queen (its RBEE_API_KEY) for later requests, if the queen accepts it. */
export async function signInToQueen(queenUrl: string, key: string): Promise<void> {
  const wrong = new Error('That is not the key of this queen.')
  const headers = { Authorization: `Bearer ${key}` }
  const res = await send(queenUrl, '/v1/models', { headers }, 8000).catch((error: unknown) => {
    // The key has a character that no header can have, such as a curly quote
    throw error instanceof TypeError ? wrong : error
  })
  if (res.status === 401) throw wrong
  await throwIfRefused(res, 'The queen did not answer')
  setHiveToken(queenUrl, key)
}

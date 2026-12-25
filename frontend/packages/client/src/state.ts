// The live state of a hive or a queen, from its /v1/state/stream.
import type { HiveSnapshot, QueenSnapshot } from './generated'
import { authHeaders, fetchWithTimeout, needsPairing, setHiveToken, throwIfRefused } from './http'
import { readEvents } from './sse'

const RETRY_MS = 2000

const pause = (ms: number, signal: AbortSignal) =>
  new Promise<void>((resolve) => {
    const timer = setTimeout(resolve, ms)
    signal.addEventListener('abort', () => {
      clearTimeout(timer)
      resolve()
    })
  })

/**
 * Follow the state of the hive or queen at `baseUrl` until the returned function is called, connecting again after a
 * loss. Each event is the whole state.
 * `onConnection(true)` means open and data seen within 30 s; the last snapshot stays valid as the last known state.
 * `refused` tells that this browser must first get a token: it connects by itself once there is one.
 */
export function subscribe<Snapshot extends HiveSnapshot | QueenSnapshot>(
  baseUrl: string,
  onSnapshot: (snapshot: Snapshot) => void,
  onConnection: (connected: boolean, refused: boolean) => void,
): () => void {
  const stop = new AbortController()

  const follow = async () => {
    const connection = new AbortController()
    const close = () => connection.abort()
    stop.signal.addEventListener('abort', close)
    try {
      const url = `${baseUrl}/v1/state/stream`
      const res = await fetchWithTimeout(url, { headers: authHeaders(baseUrl) }, 15_000, connection)
      await throwIfRefused(baseUrl, res, 'State request failed')
      if (!res.body) return
      for await (const data of readEvents(res.body)) {
        if (stop.signal.aborted) return
        onConnection(true, false)
        if (data !== null) onSnapshot(JSON.parse(data) as Snapshot)
      }
    } finally {
      connection.abort()
      stop.signal.removeEventListener('abort', close)
    }
  }

  const run = async () => {
    while (!stop.signal.aborted) {
      const error = await follow().catch((error: unknown) => error)
      if (stop.signal.aborted) return
      onConnection(false, needsPairing(error))
      await pause(RETRY_MS, stop.signal)
    }
  }
  void run()

  return () => stop.abort()
}

/** Store the key of a queen (its RBEE_API_KEY) for later requests, if the queen accepts it. */
export async function signInToQueen(queenUrl: string, key: string): Promise<void> {
  const headers = { Authorization: `Bearer ${key}` }
  const res = await fetchWithTimeout(`${queenUrl}/v1/models`, { headers }, 8000)
  if (res.status === 401) throw new Error('That is not the key of this queen.')
  await throwIfRefused(queenUrl, res, 'The queen did not answer')
  setHiveToken(queenUrl, key)
}

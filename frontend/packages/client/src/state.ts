// Live state of a queen: its machines and their workers, from /v1/heartbeats/stream.
// A hive serves the same address with only its own telemetry.
import type { HiveEvent, ProcessStats, QueenEvent } from './generated'
import { authHeaders, fetchWithTimeout, needsPairing, setHiveToken, throwIfRefused } from './http'
import { readEvents } from './sse'

export type MachineWorker = Pick<ProcessStats, 'pid' | 'instance' | 'model'>

export interface MachineState {
  id: string
  workers: MachineWorker[]
}

export interface Snapshot {
  machines: MachineState[]
}

/** The parts of the events that are used here. */
type StateEvent =
  | Pick<Extract<QueenEvent, { type: 'queen' }>, 'type' | 'hive_ids'>
  | { type: 'hive_telemetry' | HiveEvent['type']; hive_id: string; workers: MachineWorker[] }

const byId = (a: { id: string }, b: { id: string }) => a.id.localeCompare(b.id)

/** The queen's list of hives decides which machines there are; telemetry says what runs on one. */
export function applyStateEvent(snapshot: Snapshot, event: StateEvent): Snapshot {
  switch (event.type) {
    case 'queen': {
      const known = new Map(snapshot.machines.map((machine) => [machine.id, machine]))
      const machines = event.hive_ids.map((id) => known.get(id) ?? { id, workers: [] })
      return { machines: machines.sort(byId) }
    }
    case 'telemetry':
    case 'hive_telemetry': {
      const others = snapshot.machines.filter((machine) => machine.id !== event.hive_id)
      const machines = [...others, { id: event.hive_id, workers: event.workers }]
      return { machines: machines.sort(byId) }
    }
    default:
      return snapshot
  }
}

const SILENCE_MS = 30_000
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
 * Follow the state at `baseUrl` until the returned function is called, connecting again after a loss.
 * `onConnection(true)` means open and data seen within 30 s; the last snapshot stays valid as the last known state.
 * `refused` tells that this browser must first get a token: it connects by itself once there is one.
 */
export function subscribe(
  baseUrl: string,
  onSnapshot: (snapshot: Snapshot) => void,
  onConnection: (connected: boolean, refused: boolean) => void,
): () => void {
  const stop = new AbortController()
  let snapshot: Snapshot = { machines: [] }

  const follow = async () => {
    const connection = new AbortController()
    const close = () => connection.abort()
    stop.signal.addEventListener('abort', close)
    try {
      const url = `${baseUrl}/v1/heartbeats/stream`
      const res = await fetchWithTimeout(url, { headers: authHeaders(baseUrl) }, 15_000, connection)
      await throwIfRefused(baseUrl, res, 'State request failed')
      if (!res.body) return
      for await (const { data, type } of readEvents(res.body, () => SILENCE_MS)) {
        if (stop.signal.aborted) return
        onConnection(true, false)
        if (type === 'comment') continue
        snapshot = applyStateEvent(snapshot, JSON.parse(data) as QueenEvent | HiveEvent)
        onSnapshot(snapshot)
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

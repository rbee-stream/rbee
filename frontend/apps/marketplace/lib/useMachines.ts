'use client'

// The user's connected machines, and what is known of each. rbee.stream has no accounts: the list lives in the
// localStorage of this browser, and the state comes straight from the rbee-hive of each machine, which tells every
// change. All components read this one store, so each machine has one connection per page.

import {
  subscribe as follow,
  HivePairingError,
  type HiveSnapshot,
  needsPairing,
  OtherVersionError,
  unpairHive,
} from '@rbee/client'
import { useSyncExternalStore } from 'react'

export interface Machine {
  id: string
  name: string
  url: string
  addedAt: string
}

export type MachineState =
  | { kind: 'checking' }
  | { kind: 'offline' }
  /** Online, but takes no orders from this browser until it pairs. `again`: it was paired, and the token is gone. */
  | { kind: 'needs-pairing'; again: boolean }
  /** Online, but takes no orders from this website */
  | { kind: 'refused'; message: string }
  /** Online, but speaks another protocol than this page. The message says which of them to update. */
  | { kind: 'other-version'; message: string }
  /** Online, takes orders, and has told its state */
  | { kind: 'ready' }

interface Known {
  state: MachineState
  /** The last that the machine told of itself. Absent until it did. */
  snapshot?: HiveSnapshot
}

export type KnownMachine = Machine & Known

export interface Machines {
  machines: KnownMachine[]
  ready: KnownMachine[]
}

// The list

const STORAGE_KEY = 'rbee.machines.v1'
const EMPTY: Machine[] = []

let cachedRaw: string | null = null
let cachedList: Machine[] = EMPTY

function readMachines(): Machine[] {
  let raw: string | null = null
  try {
    raw = window.localStorage.getItem(STORAGE_KEY)
  } catch {
    return cachedList
  }
  if (raw === cachedRaw) return cachedList
  cachedRaw = raw
  try {
    const parsed = raw ? (JSON.parse(raw) as Machine[]) : EMPTY
    cachedList = Array.isArray(parsed) ? parsed : EMPTY
  } catch {
    cachedList = EMPTY
  }
  return cachedList
}

function writeMachines(machines: Machine[]) {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(machines))
  } catch {
    // Storage blocked (private mode): the change lasts until reload.
    cachedRaw = null
    cachedList = machines
  }
  update()
}

export function addMachine(name: string, url: string) {
  const machines = readMachines()
  if (machines.some((m) => m.url === url)) writeMachines(machines.map((m) => (m.url === url ? { ...m, name } : m)))
  else writeMachines([...machines, { id: crypto.randomUUID(), name, url, addedAt: new Date().toISOString() }])
}

/** Take a machine off the list, after it revoked this browser's token. Throws when it could not. */
export async function removeMachine({ id, url }: Machine): Promise<void> {
  await unpairHive(url)
  writeMachines(readMachines().filter((m) => m.id !== id))
}

// What is known of the machines on it, by address

const CHECKING: Known = { state: { kind: 'checking' } }
const NONE: Machines = { machines: [], ready: [] }

const known = new Map<string, Known>()
/** Ends the connection to a machine */
const connections = new Map<string, () => void>()
const listeners = new Set<() => void>()
let current = NONE

/** The state of a machine that does not tell it, from the reason that the request gave */
function stateAfter(error: unknown, before: MachineState): MachineState {
  if (needsPairing(error)) {
    // The refused token is forgotten, so the next request has none and gets another reason.
    const again = error.reason === 'invalid_token' || (before.kind === 'needs-pairing' && before.again)
    return { kind: 'needs-pairing', again }
  }
  if (error instanceof HivePairingError) return { kind: 'refused', message: error.message }
  if (error instanceof OtherVersionError) return { kind: 'other-version', message: error.message }
  return { kind: 'offline' }
}

function publish() {
  const machines = readMachines().map((machine) => ({ ...machine, ...(known.get(machine.url) ?? CHECKING) }))
  current = { machines, ready: machines.filter((machine) => machine.state.kind === 'ready') }
  for (const listener of listeners) listener()
}

function connect(url: string) {
  const learn = (now: Known) => {
    known.set(url, now)
    publish()
  }
  return follow(
    url,
    (snapshot: HiveSnapshot) => learn({ state: { kind: 'ready' }, snapshot }),
    (connected, error) => {
      if (connected) return
      const before = known.get(url) ?? CHECKING
      learn({ ...before, state: stateAfter(error, before.state) })
    },
  )
}

/**
 * Follow the machines on the list, and no other. A page in the background follows none, because a browser opens only
 * about six connections to one address, over all its pages.
 */
function update() {
  const listed = new Set(readMachines().map((machine) => machine.url))
  const wanted = listeners.size > 0 && document.visibilityState !== 'hidden' ? listed : new Set<string>()
  for (const [url, disconnect] of connections) {
    if (wanted.has(url)) continue
    disconnect()
    connections.delete(url)
  }
  for (const url of known.keys()) if (!listed.has(url)) known.delete(url)
  for (const url of wanted) if (!connections.has(url)) connections.set(url, connect(url))
  publish()
}

/** Ask a machine again now, such as after a pairing. */
export function reconnect(url: string) {
  connections.get(url)?.()
  connections.delete(url)
  known.delete(url)
  update()
}

function subscribe(listener: () => void) {
  listeners.add(listener)
  if (listeners.size === 1) {
    window.addEventListener('storage', update)
    document.addEventListener('visibilitychange', update)
    update()
  }
  return () => {
    listeners.delete(listener)
    if (listeners.size > 0) return
    window.removeEventListener('storage', update)
    document.removeEventListener('visibilitychange', update)
    known.clear()
    update()
  }
}

/** The machines of this browser with their state, also when another tab changes the list. */
export function useMachines(): Machines {
  return useSyncExternalStore(
    subscribe,
    () => current,
    () => NONE,
  )
}

// What a machine says of one model

export interface ModelOnMachine {
  /** `absent`: the machine has no such model, or only the part that `percent` tells */
  stage: 'absent' | 'downloading' | 'ready' | 'starting' | 'running'
  percent?: number
  /** The job that downloads it */
  jobId?: string
  /** Why its last worker failed */
  failure?: string
}

export function modelOn(snapshot: HiveSnapshot | undefined, id: string): ModelOnMachine {
  const model = snapshot?.models.find((model) => model.id === id)
  if (!snapshot || !model) return { stage: 'absent' }
  const percent = model.percent != null && { percent: Math.round(model.percent) }
  if (model.state === 'partial') return { stage: 'absent', ...percent }
  if (model.state === 'downloading') {
    return {
      stage: 'downloading',
      ...percent,
      ...(model.job_id && { jobId: model.job_id }),
    }
  }
  const workers = snapshot.workers.filter((worker) => worker.model === id)
  if (workers.some((worker) => worker.state === 'ready')) return { stage: 'running' }
  if (workers.some((worker) => worker.state === 'starting')) return { stage: 'starting' }
  const failure = workers.find((worker) => worker.state === 'failed')?.reason
  return { stage: 'ready', ...(failure && { failure }) }
}

/** A request of this page that failed */
export interface Failure {
  doing: 'download' | 'start'
  /** Of a download that the machine had accepted */
  jobId?: string | undefined
  message: string
}

/** Whether the machine has gone on with the model since the request failed, from here or from another place. */
export function isOvertaken({ doing, jobId }: Failure, on: ModelOnMachine): boolean {
  if (on.stage === 'absent') return false
  if (on.stage === 'ready') return doing === 'download'
  // The end of a job can arrive before the machine tells that the download is gone.
  return on.stage !== 'downloading' || on.jobId !== jobId
}

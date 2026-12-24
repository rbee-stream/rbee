// The operations of rbee-hive, the service that runs on each of the user's machines.
// No rbee.stream server sits in between: the browser talks to the hive directly.
import type { Backend, Device, HiveOperation, InstalledWorker, ModelInfo, ModelList, WorkerProcess } from './generated'
import { authHeaders, fetchWithTimeout, forgetHiveToken, setHiveToken, throwIfRefused } from './http'
import { type JobOutcome, type JobRequest, type OnProgress, runJob } from './jobs'
import { installedWorkersIn, runningWorkersIn } from './legacy'

/** Port rbee-hive listens on (bin/99_shared_crates/env-config, default 7835). */
const HIVE_PORT = 7835
export const DEFAULT_HIVE_URL = `http://localhost:${HIVE_PORT}`

/** hive_id a hive uses for itself. A 0.1.x hive refuses an operation without it. */
const SELF_HIVE_ID = 'localhost'

/** A 0.1.x hive does not say the backend and index. For a CPU, vram_gb is system RAM. */
export type HiveDevice = Omit<Device, 'backend' | 'index'> & Partial<Pick<Device, 'backend' | 'index'>>

export type HiveModel = ModelInfo

/**
 * The address of a hive as the user typed it, or null when it is not an address. A bare host means the hive's own
 * port; https means a proxy, which has its own.
 */
export function normalizeHiveUrl(input: string): string | null {
  const parts = /^(?:(https?):\/\/)?([^\s/?#]+)([^\s?#]*)(?:[?#]\S*)?$/i.exec(input.trim())
  if (!parts) return null
  const scheme = (parts[1] ?? 'http').toLowerCase()
  const host = parts[2] ?? ''
  // Read from the text, because URL drops a port that is the scheme's default.
  const port = scheme === 'https' || /:\d+$/.test(host) ? '' : `:${HIVE_PORT}`
  const url = `${scheme}://${host}${port}${(parts[3] ?? '').replace(/\/+$/, '')}`
  try {
    new URL(url)
    return url
  } catch {
    return null
  }
}

// ---------------------------------------------------------------------------------------------
// Pairing
// ---------------------------------------------------------------------------------------------

/** The hive refused the pairing code: mistyped, or already used. */
export class HiveBadCodeError extends Error {}

/**
 * Pair this browser with a hive using the one-time code the hive printed (`XXXX-XXXX`; case,
 * dashes and spaces don't matter). Stores the token for later requests.
 */
export async function pairHive(hiveUrl: string, code: string): Promise<void> {
  const res = await fetchWithTimeout(
    `${hiveUrl}/v1/pair`,
    { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ code }) },
    8000,
  )
  if (res.status === 401) {
    throw new HiveBadCodeError('That pairing code is wrong or was already used. Check the code the machine printed.')
  }
  await throwIfRefused(hiveUrl, res, 'Pairing failed')
  const { token } = (await res.json()) as { token: string }
  setHiveToken(hiveUrl, token)
}

/** Revoke this browser's token on the hive (best effort) and forget it here. */
export async function unpairHive(hiveUrl: string): Promise<void> {
  const headers = authHeaders(hiveUrl)
  forgetHiveToken(hiveUrl)
  if (!headers.Authorization) return
  try {
    await fetchWithTimeout(`${hiveUrl}/v1/pair`, { method: 'DELETE', headers }, 4000)
  } catch {
    // Offline machine: the token is gone from this browser either way.
  }
}

// ---------------------------------------------------------------------------------------------
// The machine
// ---------------------------------------------------------------------------------------------

/** True when a hive answers at this address. */
export async function checkHealth(hiveUrl: string): Promise<boolean> {
  try {
    const res = await fetchWithTimeout(`${hiveUrl}/health`, {}, 2500)
    return res.ok && (await res.text()).trim() === 'ok'
  } catch {
    return false
  }
}

export async function getDevices(hiveUrl: string): Promise<HiveDevice[]> {
  const res = await fetchWithTimeout(`${hiveUrl}/v1/capabilities`, { headers: authHeaders(hiveUrl) }, 8000)
  await throwIfRefused(hiveUrl, res, 'Capabilities request failed')
  const body = (await res.json()) as { devices?: HiveDevice[] }
  return body.devices ?? []
}

/** Largest memory a model can use on this machine: the biggest GPU, else system RAM. */
export function usableMemoryGb(devices: HiveDevice[]): { gb: number; onGpu: boolean } {
  const gpus = devices.filter((d) => d.device_type === 'gpu' && d.vram_gb)
  if (gpus.length > 0) return { gb: Math.max(...gpus.map((d) => d.vram_gb ?? 0)), onGpu: true }
  const cpu = devices.find((d) => d.device_type === 'cpu')
  return { gb: cpu?.vram_gb ?? 0, onGpu: false }
}

/**
 * Worker and device to ask for on a machine with these devices, or null when the hive names the backend of its
 * devices: then it chooses itself. A 0.1.x hive must be told, and its GPUs are always NVIDIA.
 */
export function workerBackendFor(devices: HiveDevice[]): { worker: Backend; device: number } | null {
  if (devices.some((d) => d.backend)) return null
  const gpu = devices.find((d) => d.device_type === 'gpu')
  if (gpu) return { worker: 'cuda', device: Number(gpu.id.replace(/\D+/g, '')) || 0 }
  return { worker: 'cpu', device: 0 }
}

// ---------------------------------------------------------------------------------------------
// Operations
// ---------------------------------------------------------------------------------------------

const forHive = (operation: HiveOperation): JobRequest => ({ ...operation, hive_id: SELF_HIVE_ID })

/** Run a job that is not cancelled from here; its value, or an error when it failed. */
async function resultOf(hiveUrl: string, request: JobRequest, onProgress?: OnProgress): Promise<unknown> {
  const outcome = await runJob(hiveUrl, request, onProgress)
  if (outcome.end !== 'done') throw new Error(outcome.end === 'failed' ? outcome.message : 'Cancelled.')
  return outcome.value
}

export async function listModels(hiveUrl: string): Promise<HiveModel[]> {
  const result = (await resultOf(hiveUrl, forHive({ operation: 'model_list' }))) as Partial<ModelList> | undefined
  // A 0.1.x hive lists only models it has, without a state.
  return (result?.models ?? []).map((model) => ({ ...model, state: model.state ?? 'ready' }))
}

/** Download a HuggingFace GGUF model. `model` is "org/repo" or "org/repo:file.gguf". */
export function downloadModel(
  hiveUrl: string,
  model: string,
  onProgress?: OnProgress,
  signal?: AbortSignal,
): Promise<JobOutcome> {
  return runJob(hiveUrl, forHive({ operation: 'model_download', model }), onProgress, signal)
}

export async function deleteModel(hiveUrl: string, id: string): Promise<void> {
  await resultOf(hiveUrl, forHive({ operation: 'model_delete', id }))
}

/** Start a worker that serves `model` on the best of the machine's `devices`. */
export function spawnWorker(
  hiveUrl: string,
  model: string,
  devices: HiveDevice[],
  onProgress?: OnProgress,
): Promise<JobOutcome> {
  return runJob(hiveUrl, forHive({ operation: 'worker_spawn', model, ...workerBackendFor(devices) }), onProgress)
}

/** The workers in a job's result. A 0.1.x hive gives no result but prints them, for `inLines` to find. */
async function workersOf<T>(
  hiveUrl: string,
  operation: HiveOperation,
  inLines: (lines: string[]) => T[],
): Promise<T[]> {
  const lines: string[] = []
  const result = await resultOf(hiveUrl, forHive(operation), (line) => lines.push(line))
  return (result as { workers: T[] } | undefined)?.workers ?? inLines(lines)
}

export function listWorkers(hiveUrl: string): Promise<WorkerProcess[]> {
  return workersOf(hiveUrl, { operation: 'worker_process_list' }, runningWorkersIn)
}

export async function stopWorker(hiveUrl: string, pid: number): Promise<void> {
  await resultOf(hiveUrl, forHive({ operation: 'worker_process_delete', pid }))
}

export function listInstalledWorkers(hiveUrl: string): Promise<InstalledWorker[]> {
  return workersOf(hiveUrl, { operation: 'worker_list_installed' }, installedWorkersIn)
}

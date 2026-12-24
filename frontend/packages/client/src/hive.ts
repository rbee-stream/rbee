// The operations of rbee-hive, the service that runs on each of the user's machines.
// No rbee.stream server sits in between: the browser talks to the hive directly.
import type {
  Capabilities,
  Device,
  HiveOperation,
  InstalledWorker,
  InstalledWorkers,
  ModelInfo,
  ModelList,
  WorkerProcess,
  WorkerProcesses,
} from './generated'
import { authHeaders, fetchWithTimeout, forgetHiveToken, setHiveToken, throwIfRefused } from './http'
import { type JobOutcome, type OnProgress, runJob } from './jobs'

/** Port rbee-hive listens on (crates/daemon, default 7835). */
const HIVE_PORT = 7835
export const DEFAULT_HIVE_URL = `http://localhost:${HIVE_PORT}`

export type HiveDevice = Device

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
  return ((await res.json()) as Capabilities).devices
}

/** Largest memory a model can use on this machine: the biggest GPU, else system RAM. */
export function usableMemoryGb(devices: HiveDevice[]): { gb: number; onGpu: boolean } {
  const gpus = devices.filter((d) => d.device_type === 'gpu' && d.vram_gb)
  if (gpus.length > 0) return { gb: Math.max(...gpus.map((d) => d.vram_gb ?? 0)), onGpu: true }
  const cpu = devices.find((d) => d.device_type === 'cpu')
  return { gb: cpu?.vram_gb ?? 0, onGpu: false }
}

// ---------------------------------------------------------------------------------------------
// Operations
// ---------------------------------------------------------------------------------------------

/** Run a job that is not cancelled from here; its value, or an error when it failed. */
async function resultOf(hiveUrl: string, operation: HiveOperation): Promise<unknown> {
  const outcome = await runJob(hiveUrl, operation)
  if (outcome.end !== 'done') throw new Error(outcome.end === 'failed' ? outcome.message : 'Cancelled.')
  return outcome.value
}

export async function listModels(hiveUrl: string): Promise<HiveModel[]> {
  return ((await resultOf(hiveUrl, { operation: 'model_list' })) as ModelList).models
}

/** Download a HuggingFace GGUF model. `model` is "org/repo" or "org/repo:file.gguf". */
export function downloadModel(
  hiveUrl: string,
  model: string,
  onProgress?: OnProgress,
  signal?: AbortSignal,
): Promise<JobOutcome> {
  return runJob(hiveUrl, { operation: 'model_download', model }, onProgress, signal)
}

export async function deleteModel(hiveUrl: string, id: string): Promise<void> {
  await resultOf(hiveUrl, { operation: 'model_delete', id })
}

/** Start a worker that serves `model`. The hive chooses the device. */
export function spawnWorker(hiveUrl: string, model: string, onProgress?: OnProgress): Promise<JobOutcome> {
  return runJob(hiveUrl, { operation: 'worker_spawn', model }, onProgress)
}

export async function listWorkers(hiveUrl: string): Promise<WorkerProcess[]> {
  return ((await resultOf(hiveUrl, { operation: 'worker_process_list' })) as WorkerProcesses).workers
}

export async function stopWorker(hiveUrl: string, pid: number): Promise<void> {
  await resultOf(hiveUrl, { operation: 'worker_process_delete', pid })
}

export async function listInstalledWorkers(hiveUrl: string): Promise<InstalledWorker[]> {
  return ((await resultOf(hiveUrl, { operation: 'worker_list_installed' })) as InstalledWorkers).workers
}

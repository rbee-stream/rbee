// Browser client for rbee-hive, the service that runs on each of the user's machines.
//
// The website talks to a hive directly from the browser: no rbee.stream server sits in between.
// Every action is a job: POST /v1/jobs with {"operation": "...", ...fields}, then read the job's
// server-sent event stream. Plain messages are progress lines; `data` events carry structured
// results as {action, payload}; the stream ends with [DONE], [ERROR] <message> or [CANCELLED].
// Wire format: bin/20_rbee_hive/src/http/jobs.rs and bin/97_contracts/operations-contract.

/** Port rbee-hive listens on (bin/99_shared_crates/env-config, default 7835). */
export const DEFAULT_HIVE_URL = 'http://localhost:7835'

/** hive_id a hive uses for itself. Every operation carries it. */
const SELF_HIVE_ID = 'localhost'

export interface HiveDevice {
  id: string
  name: string
  /** "gpu" (NVIDIA, via nvidia-smi) or "cpu". For "cpu", vram_gb is system RAM. */
  device_type: string
  vram_gb?: number | null
  compute_capability?: string | null
}

export interface HiveModel {
  id: string
  name: string
  size: number
  path: string
  loaded: boolean
}

export type JobOutcome = { status: 'done' } | { status: 'error'; message: string } | { status: 'cancelled' }

export interface JobHandlers {
  /** A human-readable progress line. */
  onLine?: (line: string) => void
  /** A structured result. */
  onData?: (action: string, payload: unknown) => void
}

/**
 * Narration arrives formatted for a terminal: ANSI colours and a prefix naming the Rust function
 * and action ("rbee_hive::operations::model::handle_model_list  model_list_start", or
 * "<Vendor as Trait>::download hf_find_gguf"), on its own line or in front of the message.
 * Keep only the message.
 */
const NARRATION_PREFIX = /^.*::\w+\s+[a-z][a-z0-9_]*(?:\s+|$)/
// biome-ignore lint/suspicious/noControlCharactersInRegex: matches ANSI colour escape codes
const ANSI_ESCAPE = /\u001b\[[0-9;]*m/g

export function cleanNarration(raw: string): string {
  return raw
    .replace(ANSI_ESCAPE, '')
    .split('\n')
    .map((line) => (/^\s*(<|\w+::)/.test(line) ? line.replace(NARRATION_PREFIX, '') : line).trim())
    .filter(Boolean)
    .join(' ')
}

export function normalizeHiveUrl(input: string): string {
  let url = input.trim().replace(/\/+$/, '')
  if (!/^https?:\/\//.test(url)) url = `http://${url}`
  // A bare host means the default port.
  if (!/:\d+$/.test(new URL(url).host)) url = `${url}:7835`
  return url
}

async function fetchWithTimeout(url: string, init: RequestInit = {}, timeoutMs = 4000): Promise<Response> {
  const controller = new AbortController()
  const timer = setTimeout(() => controller.abort(), timeoutMs)
  try {
    return await fetch(url, { ...init, signal: controller.signal })
  } finally {
    clearTimeout(timer)
  }
}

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
  const res = await fetchWithTimeout(`${hiveUrl}/v1/capabilities`, {}, 8000)
  if (!res.ok) throw new Error(`Capabilities request failed (${res.status})`)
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

/** Submit a job and stream it to the end. Aborting the signal cancels the job on the hive. */
export async function runJob(
  hiveUrl: string,
  operation: Record<string, unknown> & { operation: string },
  handlers: JobHandlers = {},
  signal?: AbortSignal,
): Promise<JobOutcome> {
  const res = await fetchWithTimeout(
    `${hiveUrl}/v1/jobs`,
    { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(operation) },
    8000,
  )
  if (!res.ok) throw new Error(`The machine rejected the request (${res.status}): ${await res.text()}`)
  const { job_id, sse_url } = (await res.json()) as { job_id: string; sse_url: string }

  return new Promise<JobOutcome>((resolve, reject) => {
    const source = new EventSource(`${hiveUrl}${sse_url}`)
    let finished = false
    const finish = (outcome: JobOutcome) => {
      finished = true
      source.close()
      signal?.removeEventListener('abort', onAbort)
      resolve(outcome)
    }
    const onAbort = () => {
      void fetch(`${hiveUrl}/v1/jobs/${job_id}`, { method: 'DELETE' }).catch(() => {})
      finish({ status: 'cancelled' })
    }
    signal?.addEventListener('abort', onAbort)

    source.onmessage = (event: MessageEvent<string>) => {
      const line = event.data
      if (line === '[DONE]') return finish({ status: 'done' })
      if (line === '[CANCELLED]') return finish({ status: 'cancelled' })
      if (line.startsWith('[ERROR]')) return finish({ status: 'error', message: line.slice(7).trim() })
      const text = cleanNarration(line)
      if (text) handlers.onLine?.(text)
    }
    source.addEventListener('data', (event) => {
      try {
        const { action, payload } = JSON.parse((event as MessageEvent<string>).data) as {
          action: string
          payload: unknown
        }
        handlers.onData?.(action, payload)
      } catch {
        // Ignore malformed data events.
      }
    })
    source.onerror = () => {
      if (finished) return
      source.close()
      signal?.removeEventListener('abort', onAbort)
      reject(new Error('Lost the connection to the machine.'))
    }
  })
}

export async function listModels(hiveUrl: string): Promise<HiveModel[]> {
  let models: HiveModel[] = []
  const outcome = await runJob(
    hiveUrl,
    { operation: 'model_list', hive_id: SELF_HIVE_ID },
    {
      onData: (action, payload) => {
        if (action === 'model_list') models = (payload as { models?: HiveModel[] }).models ?? []
      },
    },
  )
  if (outcome.status === 'error') throw new Error(outcome.message)
  return models
}

/** Download a HuggingFace GGUF model. `model` is "org/repo" or "org/repo:file.gguf". */
export function downloadModel(hiveUrl: string, model: string, handlers: JobHandlers, signal?: AbortSignal) {
  return runJob(hiveUrl, { operation: 'model_download', hive_id: SELF_HIVE_ID, model }, handlers, signal)
}

/** Start a worker process serving `model`. `worker` is the backend: "cuda", "metal" or "cpu". */
export function spawnWorker(
  hiveUrl: string,
  model: string,
  worker: string,
  device: number,
  handlers: JobHandlers,
  signal?: AbortSignal,
) {
  return runJob(hiveUrl, { operation: 'worker_spawn', hive_id: SELF_HIVE_ID, model, worker, device }, handlers, signal)
}

/** Backend to start a worker with on a machine with these devices. */
export function workerBackendFor(devices: HiveDevice[]): { worker: string; device: number } {
  const gpu = devices.find((d) => d.device_type === 'gpu')
  if (gpu) return { worker: 'cuda', device: Number(gpu.id.replace(/\D+/g, '')) || 0 }
  return { worker: 'cpu', device: 0 }
}

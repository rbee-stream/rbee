// Browser client for rbee-hive, the service that runs on each of the user's machines.
//
// The website talks to a hive directly from the browser: no rbee.stream server sits in between.
// Every action is a job: POST /v1/jobs with {"operation": "...", ...fields}, then read the job's
// server-sent event stream. Plain messages are progress lines; `data` events carry structured
// results as {action, payload}; the stream ends with [DONE], [ERROR] <message> or [CANCELLED].
// Wire format: bin/20_rbee_hive/src/http/jobs.rs and bin/97_contracts/operations-contract.
//
// A hive only obeys a website after pairing: the hive prints a one-time code, the user types it
// here, and POST /v1/pair returns a bearer token. Every protected request (capabilities, jobs,
// cancel) carries `Authorization: Bearer <token>`; EventSource cannot set headers, so the job
// stream takes `?token=`. Tokens are kept per machine URL in localStorage.
// Protocol: bin/20_rbee_hive/BROWSER_PAIRING.md.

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

// ---------------------------------------------------------------------------------------------
// Pairing tokens
// ---------------------------------------------------------------------------------------------

const TOKENS_KEY = 'rbee.hiveTokens.v1'

function readTokens(): Record<string, string> {
  try {
    const parsed = JSON.parse(window.localStorage.getItem(TOKENS_KEY) ?? '{}') as unknown
    return parsed && typeof parsed === 'object' ? (parsed as Record<string, string>) : {}
  } catch {
    return {}
  }
}

function writeTokens(tokens: Record<string, string>) {
  try {
    window.localStorage.setItem(TOKENS_KEY, JSON.stringify(tokens))
  } catch {
    // Storage blocked (private mode): the user pairs again next visit.
  }
}

/** Token this browser holds for the hive at `hiveUrl`, if paired. */
export function getHiveToken(hiveUrl: string): string | null {
  if (typeof window === 'undefined') return null
  return readTokens()[hiveUrl] ?? null
}

/** True when this browser has a token for the hive. It may still have been revoked. */
export function isPaired(hiveUrl: string): boolean {
  return getHiveToken(hiveUrl) !== null
}

function setHiveToken(hiveUrl: string, token: string) {
  writeTokens({ ...readTokens(), [hiveUrl]: token })
}

/** Drop the stored token for the hive (e.g. after the hive rejected it). */
export function forgetHiveToken(hiveUrl: string) {
  const tokens = readTokens()
  delete tokens[hiveUrl]
  writeTokens(tokens)
}

/** Why the hive refused a request from this browser. */
export type HivePairingReason = 'pairing_required' | 'invalid_token' | 'origin_not_allowed'

/**
 * The hive needs this browser to pair first (`pairing_required`, `invalid_token`), or refuses
 * this website altogether (`origin_not_allowed`). Show the pairing-code prompt for the first two.
 */
export class HivePairingError extends Error {
  readonly hiveUrl: string
  readonly reason: HivePairingReason

  constructor(hiveUrl: string, reason: HivePairingReason, message: string) {
    super(message)
    this.name = 'HivePairingError'
    this.hiveUrl = hiveUrl
    this.reason = reason
  }
}

/** The hive refused the pairing code: mistyped, or already used. */
export class HiveBadCodeError extends Error {}

/** True for errors that pairing (again) fixes. */
export function needsPairing(error: unknown): error is HivePairingError {
  return error instanceof HivePairingError && error.reason !== 'origin_not_allowed'
}

function authHeaders(hiveUrl: string): Record<string, string> {
  const token = getHiveToken(hiveUrl)
  return token ? { Authorization: `Bearer ${token}` } : {}
}

/**
 * Turn a 401/403 from a protected route into a HivePairingError (forgetting a rejected token).
 * Returns normally for any other status.
 */
async function throwIfPairingProblem(hiveUrl: string, res: Response): Promise<void> {
  if (res.status !== 401 && res.status !== 403) return
  let error = ''
  try {
    error = ((await res.clone().json()) as { error?: string }).error ?? ''
  } catch {
    // Not JSON: an older hive or a proxy.
  }
  if (res.status === 403 && error === 'origin_not_allowed') {
    throw new HivePairingError(
      hiveUrl,
      'origin_not_allowed',
      'This machine does not accept requests from this website.',
    )
  }
  if (res.status === 401) {
    const reason: HivePairingReason = error === 'invalid_token' ? 'invalid_token' : 'pairing_required'
    if (reason === 'invalid_token') forgetHiveToken(hiveUrl)
    throw new HivePairingError(
      hiveUrl,
      reason,
      reason === 'invalid_token'
        ? 'This machine no longer recognises this browser. Enter its pairing code again.'
        : 'Pair this browser with the machine first: enter the pairing code it printed.',
    )
  }
}

/**
 * Pair this browser with a hive using the one-time code the hive printed (`XXXX-XXXX`; case,
 * dashes and spaces don't matter). Stores the token for later requests.
 */
export async function pairHive(hiveUrl: string, code: string): Promise<{ hiveId: string }> {
  const res = await fetchWithTimeout(
    `${hiveUrl}/v1/pair`,
    { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify({ code }) },
    8000,
  )
  if (res.status === 401) {
    throw new HiveBadCodeError('That pairing code is wrong or was already used. Check the code the machine printed.')
  }
  await throwIfPairingProblem(hiveUrl, res)
  if (!res.ok) throw new Error(`Pairing failed (${res.status}): ${await res.text()}`)
  const { token, hive_id } = (await res.json()) as { token: string; hive_id: string }
  setHiveToken(hiveUrl, token)
  return { hiveId: hive_id }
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
// Requests
// ---------------------------------------------------------------------------------------------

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
  const res = await fetchWithTimeout(`${hiveUrl}/v1/capabilities`, { headers: authHeaders(hiveUrl) }, 8000)
  await throwIfPairingProblem(hiveUrl, res)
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
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', ...authHeaders(hiveUrl) },
      body: JSON.stringify(operation),
    },
    8000,
  )
  await throwIfPairingProblem(hiveUrl, res)
  if (!res.ok) throw new Error(`The machine rejected the request (${res.status}): ${await res.text()}`)
  const { job_id, sse_url } = (await res.json()) as { job_id: string; sse_url: string }

  // EventSource can't send headers; the hive accepts the token as ?token= on the job stream.
  const token = getHiveToken(hiveUrl)
  const streamUrl = token ? `${hiveUrl}${sse_url}?token=${encodeURIComponent(token)}` : `${hiveUrl}${sse_url}`

  return new Promise<JobOutcome>((resolve, reject) => {
    const source = new EventSource(streamUrl)
    let finished = false
    const finish = (outcome: JobOutcome) => {
      finished = true
      source.close()
      signal?.removeEventListener('abort', onAbort)
      resolve(outcome)
    }
    const onAbort = () => {
      void fetch(`${hiveUrl}/v1/jobs/${job_id}`, { method: 'DELETE', headers: authHeaders(hiveUrl) }).catch(() => {})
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

// Funnel events for statsfor.app (the beacon is loaded in app/layout.tsx). An event is a name and
// at most one word from a fixed list: never a machine name, address, code, token or error message.
import { HiveBadCodeError } from '@rbee/client'
import { INSTALL_COMMAND } from './constants'

type EventName =
  | 'install_cmd_copy'
  | 'machine_pair_attempt'
  | 'machine_paired'
  | 'machine_pair_fail'
  | 'model_no_gguf_deadend'
  | 'model_download_start'
  | 'model_download_done'
  | 'model_download_fail'
  | 'worker_spawn_start'
  | 'worker_spawn_done'
  | 'worker_spawn_fail'
// model_no_machine_cta is sent by the beacon itself, from a data-event attribute.

type Statsfor = ((name: string, options?: { group?: string }) => void) & { q?: unknown[][] }

export function track(name: EventName, group?: string) {
  if (typeof window === 'undefined') return
  const w = window as unknown as { statsfor?: Statsfor }
  if (!w.statsfor) {
    // The deferred beacon may not have run yet; it sends what is queued here when it does.
    const queue: unknown[][] = []
    w.statsfor = Object.assign((...args: unknown[]) => void queue.push(args), { q: queue })
  }
  w.statsfor(name, group ? { group } : undefined)
}

/** onCopy handler: counts a manual copy of a selection that includes the install line. */
export function trackInstallSelectionCopy() {
  if (window.getSelection()?.toString().includes(INSTALL_COMMAND)) track('install_cmd_copy')
}

/**
 * Why a hive at `hiveUrl` didn't answer. WebKit (Safari, and every iOS browser) refuses plain-HTTP
 * requests from an HTTPS page, so there the browser is the likely cause. This is inferred: the
 * failed request itself doesn't say why.
 */
export function unreachableReason(hiveUrl: string): 'safari_blocked' | 'unreachable' {
  const ua = navigator.userAgent
  const webkit = /iPad|iPhone|iPod/.test(ua) || /^((?!chrome|chromium|android|edg).)*safari/i.test(ua)
  return webkit && window.location.protocol === 'https:' && hiveUrl.startsWith('http:')
    ? 'safari_blocked'
    : 'unreachable'
}

export function pairFailReason(error: unknown, hiveUrl: string) {
  if (error instanceof HiveBadCodeError) return 'bad_token'
  // fetch rejects with TypeError when it can't connect, and AbortError when it times out.
  if (error instanceof TypeError || (error instanceof Error && error.name === 'AbortError')) {
    return unreachableReason(hiveUrl)
  }
  return 'error'
}

// Checked against the repository name, so only these words are ever sent.
const MODEL_FAMILIES = [
  'qwen',
  'llama',
  'mistral',
  'mixtral',
  'devstral',
  'codestral',
  'gemma',
  'phi',
  'deepseek',
  'gpt-oss',
  'glm',
  'kimi',
  'minimax',
  'granite',
  'nemotron',
  'smollm',
  'command-r',
  'falcon',
  'starcoder',
  'stable-diffusion',
  'flux',
]

/** "bartowski/Qwen2.5-7B-Instruct-GGUF" → "qwen"; the first family named wins, else "other". */
export function modelFamily(modelId: string): string {
  const repo = (modelId.split('/').pop() ?? '').toLowerCase()
  let family = 'other'
  let first = Number.POSITIVE_INFINITY
  for (const candidate of MODEL_FAMILIES) {
    // At the start of a word, so "dolphin" isn't "phi"; "TinyLlama" is still a llama.
    const at = repo.search(new RegExp(candidate === 'llama' ? candidate : `(?<![a-z])${candidate}`))
    if (at >= 0 && at < first) {
      family = candidate
      first = at
    }
  }
  return family
}

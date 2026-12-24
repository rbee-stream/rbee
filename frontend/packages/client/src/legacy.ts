// What a 0.1.x hive sends: progress is text formatted for a terminal, results are `data` events of
// {action, payload}, and the stream ends with [DONE], [ERROR] <message> or [CANCELLED].
import type { JobEvent } from './jobs'
import type { SseEvent } from './sse'

/**
 * Progress lines carry ANSI colours and a prefix naming the Rust function and action
 * ("rbee_hive::operations::model::handle_model_list  model_list_start", or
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

export function readLegacyEvent({ type, data }: SseEvent): JobEvent | null {
  if (type === 'data') {
    try {
      return { type: 'result', value: (JSON.parse(data) as { payload: unknown }).payload }
    } catch {
      return null
    }
  }
  if (type !== 'message') return null
  if (data === '[DONE]') return { type: 'done' }
  if (data === '[CANCELLED]') return { type: 'cancelled' }
  if (data.startsWith('[ERROR]')) return { type: 'failed', message: data.slice(7).trim() }
  // Sent for a job the hive does not know, or whose stream was read before. [DONE] follows it.
  if (data.startsWith('ERROR: Job channel not found')) {
    return { type: 'failed', code: 'not_found', message: 'This job is no longer on the machine.' }
  }
  const message = cleanNarration(data)
  return message ? { type: 'progress', message } : null
}

export interface InstalledWorker {
  id: string
  name: string
  version: string
  size: number
}

export interface HiveWorker {
  id: string
  /** Process id, which is what a 0.1.x hive stops a worker by. */
  pid: number
  model: string
}

/** The installed workers, which worker_list_installed prints as JSON in a progress line. */
export function installedWorkersIn(lines: string[]): InstalledWorker[] {
  const json = lines.find((line) => line.startsWith('{"workers":'))
  if (!json) throw new Error('The machine sent no list of installed workers.')
  return (JSON.parse(json) as { workers: InstalledWorker[] }).workers
}

/** The running workers among the `ps aux` lines that worker_process_list prints. */
export function runningWorkersIn(lines: string[]): HiveWorker[] {
  return lines.flatMap((line) => {
    const pid = /^\S+\s+(\d+)\s/.exec(line)?.[1]
    const id = / --worker-id (\S+)/.exec(line)?.[1]
    const model = / --model-ref (?:hf:)?(\S+)/.exec(line)?.[1]
    return pid && id ? [{ id, pid: Number(pid), model: model ?? '' }] : []
  })
}

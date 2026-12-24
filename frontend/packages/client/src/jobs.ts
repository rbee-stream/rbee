// Every action on a hive is a job: POST /v1/jobs with {"operation": "...", ...fields}, then read the
// job's server-sent event stream until its one end event.
import type { HiveOperation, JobAccepted } from './generated'
import { authHeaders, fetchWithTimeout, throwIfRefused } from './http'
import { readLegacyEvent } from './legacy'
import { LOST_CONNECTION, readEvents, type SseEvent } from './sse'

export type JobEvent =
  | { type: 'progress'; message: string; percent?: number }
  | { type: 'token'; text: string }
  | { type: 'result'; value: unknown }
  | { type: 'done' }
  | { type: 'failed'; code?: string; message: string }
  | { type: 'cancelled' }

export type JobOutcome =
  | { end: 'done'; value?: unknown }
  | { end: 'failed'; code?: string; message: string }
  | { end: 'cancelled' }

export type OnProgress = (message: string, percent?: number) => void

/** An operation of the hive that hive_id names. */
export type JobRequest = HiveOperation & { hive_id: string }

/** A hive that speaks the new protocol sends at least a comment every 10 s. */
const SILENCE_MS = 30_000

/** The event in the new protocol, or null when it is a 0.1.x hive's. */
function readNewEvent({ type, data }: SseEvent): JobEvent | null {
  if (type !== 'message' || !data.startsWith('{')) return null
  try {
    const event = JSON.parse(data) as { type?: unknown }
    return typeof event.type === 'string' ? (event as JobEvent) : null
  } catch {
    return null
  }
}

/** Start a job and follow it to its end. Aborting the signal cancels the job on the machine. */
export async function runJob(
  hiveUrl: string,
  request: JobRequest,
  onProgress?: OnProgress,
  signal?: AbortSignal,
): Promise<JobOutcome> {
  // Not tied to the signal: without the job id from the answer the job could not be cancelled.
  const res = await fetchWithTimeout(
    `${hiveUrl}/v1/jobs`,
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', ...authHeaders(hiveUrl) },
      body: JSON.stringify(request),
    },
    8000,
  )
  await throwIfRefused(hiveUrl, res, 'The machine rejected the request')
  const { job_id } = (await res.json()) as JobAccepted
  if (signal?.aborted) {
    await cancelJob(hiveUrl, job_id)
    return { end: 'cancelled' }
  }
  return followJob(hiveUrl, job_id, onProgress, signal)
}

/** Follow a job to its end. Aborting the signal cancels it on the machine; the end then says what became of it. */
export async function followJob(
  hiveUrl: string,
  jobId: string,
  onProgress?: OnProgress,
  signal?: AbortSignal,
): Promise<JobOutcome> {
  const stream = new AbortController()
  let cancelling: Promise<boolean> | undefined
  const cancel = () => {
    cancelling = cancelJob(hiveUrl, jobId)
    cancelling.catch((error) => stream.abort(error))
  }
  signal?.addEventListener('abort', cancel)
  try {
    const res = await fetchWithTimeout(
      `${hiveUrl}/v1/jobs/${encodeURIComponent(jobId)}/stream`,
      { headers: { Accept: 'text/event-stream', ...authHeaders(hiveUrl) } },
      15_000,
      stream,
    )
    await throwIfRefused(hiveUrl, res, 'The machine did not show the job')
    if (!res.body) throw new Error(LOST_CONNECTION)

    // A 0.1.x hive sends nothing while a job is quiet, so silence only counts once the new protocol shows.
    let silenceMs = Number.POSITIVE_INFINITY
    let value: unknown
    for await (const sse of readEvents(res.body, () => silenceMs)) {
      const fresh = readNewEvent(sse)
      if (fresh || sse.type === 'comment') silenceMs = SILENCE_MS
      const event = fresh ?? readLegacyEvent(sse)
      switch (event?.type) {
        case 'progress':
          onProgress?.(event.message, event.percent)
          break
        case 'result':
          value = event.value
          break
        case 'done':
          return { end: 'done', value }
        case 'failed':
          // In a 0.1.x hive the work sees the cancel too, and may end first with an error about it.
          if (!fresh && (await cancelling)) return { end: 'cancelled' }
          return { end: 'failed', message: event.message, ...(event.code ? { code: event.code } : {}) }
        case 'cancelled':
          return signal?.aborted
            ? { end: 'cancelled' }
            : { end: 'failed', code: 'unavailable', message: 'The job was stopped on the machine.' }
      }
    }
    throw new Error(LOST_CONNECTION)
  } catch (error) {
    // fetch and stream reads fail with a different text in every browser, and a timeout with AbortError.
    const lost = error instanceof TypeError || (error instanceof Error && error.name === 'AbortError')
    throw lost ? new Error(LOST_CONNECTION) : error
  } finally {
    signal?.removeEventListener('abort', cancel)
  }
}

/** Ask the machine to stop a job. False when it no longer knows the job or the job has already ended. */
export async function cancelJob(hiveUrl: string, jobId: string): Promise<boolean> {
  const res = await fetchWithTimeout(
    `${hiveUrl}/v1/jobs/${encodeURIComponent(jobId)}`,
    { method: 'DELETE', headers: authHeaders(hiveUrl) },
    15_000,
  )
  if (res.status === 404) return false
  await throwIfRefused(hiveUrl, res, 'The machine did not cancel the job')
  return true
}

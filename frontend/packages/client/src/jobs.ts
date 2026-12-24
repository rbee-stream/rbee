// Every action on a hive is a job: POST /v1/jobs with {"operation": "...", ...fields}, then read the
// job's server-sent event stream until its one end event.
import type { ErrorCode, HiveOperation, JobAccepted, JobEvent } from './generated'
import { authHeaders, fetchWithTimeout, throwIfRefused } from './http'
import { LOST_CONNECTION, readEvents } from './sse'

export type JobOutcome =
  | { end: 'done'; value?: unknown }
  | { end: 'failed'; code: ErrorCode; message: string }
  | { end: 'cancelled' }

export type OnProgress = (message: string, percent?: number) => void

/** Start a job and follow it to its end. Aborting the signal cancels the job on the machine. */
export async function runJob(
  hiveUrl: string,
  operation: HiveOperation,
  onProgress?: OnProgress,
  signal?: AbortSignal,
): Promise<JobOutcome> {
  // Not tied to the signal: without the job id from the answer the job could not be cancelled.
  const res = await fetchWithTimeout(
    `${hiveUrl}/v1/jobs`,
    {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', ...authHeaders(hiveUrl) },
      body: JSON.stringify(operation),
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
  const cancel = () => {
    cancelJob(hiveUrl, jobId).catch((error) => stream.abort(error))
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

    let value: unknown
    for await (const data of readEvents(res.body)) {
      if (data === null) continue
      const event = JSON.parse(data) as JobEvent
      switch (event.type) {
        case 'progress':
          onProgress?.(event.message, event.percent ?? undefined)
          break
        case 'result':
          value = event.value
          break
        case 'done':
          return { end: 'done', value }
        case 'failed':
          return { end: 'failed', code: event.code, message: event.message }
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

/** Ask the machine to stop a job. No error when it no longer knows the job: then there is nothing to stop. */
export async function cancelJob(hiveUrl: string, jobId: string): Promise<void> {
  const res = await fetchWithTimeout(
    `${hiveUrl}/v1/jobs/${encodeURIComponent(jobId)}`,
    { method: 'DELETE', headers: authHeaders(hiveUrl) },
    15_000,
  )
  if (res.status === 404) return
  await throwIfRefused(hiveUrl, res, 'The machine did not cancel the job')
}

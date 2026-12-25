// Every action on a hive is a job: POST /v1/jobs with {"operation": "...", ...fields}, then read the
// job's server-sent event stream until its one end event.
import type { ErrorCode, HiveOperation, JobAccepted, JobEvent } from './generated'
import { CANCEL_WAIT_MS } from './generated'
import { send, throwIfRefused } from './http'
import { LostConnectionError, readEvents } from './sse'

export type JobOutcome = { end: 'done' } | { end: 'failed'; code: ErrorCode; message: string } | { end: 'cancelled' }

export type OnProgress = (message: string, percent?: number) => void

/** Start a job. It runs to its end also when nobody follows it; only `cancelJob` with its id stops it. */
export async function startJob(hiveUrl: string, operation: HiveOperation): Promise<string> {
  const res = await send(
    hiveUrl,
    '/v1/jobs',
    { method: 'POST', headers: { 'Content-Type': 'application/json' }, body: JSON.stringify(operation) },
    8000,
  )
  await throwIfRefused(res, 'The machine rejected the request')
  return ((await res.json()) as JobAccepted).job_id
}

/** Start a job and follow it to its end. */
export async function runJob(
  hiveUrl: string,
  operation: HiveOperation,
  onProgress?: OnProgress,
  signal?: AbortSignal,
): Promise<JobOutcome> {
  return followJob(hiveUrl, await startJob(hiveUrl, operation), onProgress, signal)
}

/**
 * Follow a job to its end. Aborting the signal only stops following it: this throws then, and the job runs on.
 * A `LostConnectionError` says nothing of the job either.
 */
export async function followJob(
  hiveUrl: string,
  jobId: string,
  onProgress?: OnProgress,
  signal?: AbortSignal,
): Promise<JobOutcome> {
  const stream = new AbortController()
  const leave = () => stream.abort()
  signal?.addEventListener('abort', leave)
  try {
    signal?.throwIfAborted()
    const res = await send(
      hiveUrl,
      `/v1/jobs/${encodeURIComponent(jobId)}/stream`,
      { headers: { Accept: 'text/event-stream' } },
      15_000,
      stream,
    )
    await throwIfRefused(res, 'The machine did not show the job')
    if (!res.body) throw new LostConnectionError()

    for await (const data of readEvents(res.body)) {
      if (data === null) continue
      const event = JSON.parse(data) as JobEvent
      switch (event.type) {
        case 'progress':
          onProgress?.(event.message, event.percent ?? undefined)
          break
        case 'done':
          return { end: 'done' }
        case 'failed':
          return { end: 'failed', code: event.code, message: event.message }
        case 'cancelled':
          return { end: 'cancelled' }
      }
    }
    throw new LostConnectionError()
  } catch (error) {
    // fetch and stream reads fail with a different text in every browser, and a timeout with AbortError.
    const lost = error instanceof TypeError || (error instanceof Error && error.name === 'AbortError')
    throw lost ? new LostConnectionError() : error
  } finally {
    signal?.removeEventListener('abort', leave)
  }
}

/** Ask the machine to stop a job. No error when it no longer knows the job: then there is nothing to stop. */
export async function cancelJob(hiveUrl: string, jobId: string): Promise<void> {
  const res = await send(hiveUrl, `/v1/jobs/${encodeURIComponent(jobId)}`, { method: 'DELETE' }, CANCEL_WAIT_MS + 5000)
  if (res.status === 404) return
  await throwIfRefused(res, 'The machine did not cancel the job')
}

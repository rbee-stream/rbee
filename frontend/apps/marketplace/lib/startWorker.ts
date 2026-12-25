import { followJob, type JobOutcome, LostConnectionError, type OnProgress, spawnWorker } from '@rbee/client'
import { track } from './analytics'

/**
 * Follow a job that the machine accepted. Undefined when the connection was lost: the machine tells what became of the
 * job when it answers again.
 */
export async function followAccepted(
  hiveUrl: string,
  jobId: string,
  signal: AbortSignal,
  onProgress?: OnProgress,
): Promise<JobOutcome | undefined> {
  try {
    return await followJob(hiveUrl, jobId, onProgress, signal)
  } catch (error) {
    if (error instanceof LostConnectionError) return undefined
    throw error
  }
}

/**
 * Start a worker, follow that to its end and count how it ends. Throws when no worker came of it, or when the machine
 * did not answer: then nobody knows, and it is not counted.
 */
export async function startWorker(
  hiveUrl: string,
  model: string,
  signal: AbortSignal,
  onProgress?: OnProgress,
): Promise<void> {
  track('worker_spawn_start')
  try {
    const outcome = await followAccepted(hiveUrl, await spawnWorker(hiveUrl, model), signal, onProgress)
    if (outcome?.end === 'failed') throw new Error(outcome.message)
    if (outcome?.end === 'cancelled') throw new Error('It was stopped on the machine.')
    if (outcome) track('worker_spawn_done')
  } catch (error) {
    if (!signal.aborted && !(error instanceof LostConnectionError)) track('worker_spawn_fail', 'error')
    throw error
  }
}

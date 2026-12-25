import { LostConnectionError, type OnProgress, startDownload } from '@rbee/client'
import { modelFamily, track } from './analytics'
import { followAccepted } from './startWorker'

/**
 * Download "org/repo:file.gguf" or go on with it, follow that to its end and count how it ends. Throws when it failed,
 * or when the machine did not answer: then nobody knows, and it is not counted.
 */
export async function download(
  hiveUrl: string,
  model: string,
  signal: AbortSignal,
  onAccepted: (jobId: string) => void,
  onProgress?: OnProgress,
): Promise<void> {
  const family = modelFamily(model.split(':')[0] ?? model)
  track('model_download_start', family)
  try {
    const jobId = await startDownload(hiveUrl, model)
    onAccepted(jobId)
    const outcome = await followAccepted(hiveUrl, jobId, signal, onProgress)
    if (outcome?.end === 'failed') throw new Error(outcome.message)
    if (outcome?.end === 'done') track('model_download_done', family)
    if (outcome?.end === 'cancelled') track('model_download_fail', 'cancelled')
  } catch (error) {
    if (!signal.aborted && !(error instanceof LostConnectionError)) track('model_download_fail', 'error')
    throw error
  }
}

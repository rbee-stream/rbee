// A CivitAI model as the CivitAI API returns it, with every version and file.
import type { CivitAIModel } from '@rbee/marketplace-core'

export async function fetchCivitAIModelRaw(modelId: number): Promise<CivitAIModel> {
  const url = `https://civitai.com/api/v1/models/${modelId}`
  const response = await fetch(url, { next: { revalidate: 3600 } })

  if (!response.ok) {
    throw new Error(`CivitAI API error: ${response.status}`)
  }

  return response.json() as Promise<CivitAIModel>
}

// One catalog entry shape for every source, plus the memory estimates behind the fit check.
import { fetchCivitAIModels, fetchHuggingFaceModels, type MarketplaceModel } from '@rbee/marketplace-core'

export type ModelKind = 'chat' | 'code' | 'image'

export interface CatalogModel {
  id: string
  name: string
  org: string
  source: 'HuggingFace' | 'CivitAI'
  kind: ModelKind
  kindLabel: string
  format: 'GGUF' | 'safetensors'
  /** Approximate download size in GB, if known. */
  downloadGb?: number
  /** Approximate memory needed to run it, in GB, if known. */
  memoryGb?: number
  downloads: number
  href: string
  /** True when rbee can download it to a machine today. */
  installable: boolean
}

const KIND_LABEL: Record<ModelKind, string> = { chat: 'Chat', code: 'Code', image: 'Image' }

const round1 = (n: number) => Math.round(n * 10) / 10

/**
 * GGUF at Q4_K_M takes about 0.6 GB per billion parameters; running it needs that plus room for
 * context. Parameter count comes from the repo name ("Llama-3.1-8B" → 8).
 */
export function estimateGguf(name: string): { downloadGb: number; memoryGb: number } | undefined {
  const match = name.match(/(\d+(?:\.\d+)?)\s*[bB](?![a-zA-Z])/)
  if (!match?.[1]) return undefined
  const params = Number.parseFloat(match[1])
  if (!Number.isFinite(params) || params <= 0) return undefined
  const downloadGb = round1(params * 0.6)
  return { downloadGb, memoryGb: round1(downloadGb + 1.5) }
}

/** Image checkpoints need roughly their file size plus working memory, at least 4 GB. */
export function estimateImage(sizeBytes?: number): { downloadGb: number; memoryGb: number } | undefined {
  if (!sizeBytes) return undefined
  const downloadGb = round1(sizeBytes / 1024 ** 3)
  return { downloadGb, memoryGb: round1(Math.max(4, downloadGb + 1.5)) }
}

export function fromHuggingFace(model: MarketplaceModel): CatalogModel {
  const isCode = /coder|code/i.test(model.id)
  const kind: ModelKind = isCode ? 'code' : 'chat'
  // The list API's name is the full repo id ("org/Model-7B-GGUF"); show only the model part.
  const repo = model.name.split('/').pop() ?? model.name
  const est = estimateGguf(repo)
  return {
    id: model.id,
    name: repo.replace(/-GGUF$/i, '').replace(/[-_]/g, ' '),
    org: model.author,
    source: 'HuggingFace',
    kind,
    kindLabel: KIND_LABEL[kind],
    format: 'GGUF',
    ...(est ?? {}),
    downloads: model.downloads,
    href: `/models/huggingface/${encodeURIComponent(model.id)}`,
    installable: true,
  }
}

export function fromCivitAI(model: MarketplaceModel): CatalogModel {
  const est = estimateImage(model.sizeBytes)
  return {
    id: model.id,
    name: model.name,
    org: model.author,
    source: 'CivitAI',
    kind: 'image',
    kindLabel: KIND_LABEL.image,
    format: 'safetensors',
    ...(est ?? {}),
    downloads: model.downloads,
    href: `/models/civitai/${model.id}`,
    // rbee-hive only downloads HuggingFace GGUF models so far.
    installable: false,
  }
}

/** Hand-picked GGUF repos that are not gated, so a machine can download them without a HuggingFace token. */
export const FEATURED_MODELS: CatalogModel[] = [
  {
    id: 'bartowski/Meta-Llama-3.1-8B-Instruct-GGUF',
    name: 'Llama 3.1 8B Instruct',
    org: 'meta-llama',
    kind: 'chat',
    downloadGb: 4.9,
    memoryGb: 6.4,
  },
  {
    id: 'Qwen/Qwen2.5-Coder-7B-Instruct-GGUF',
    name: 'Qwen2.5 Coder 7B Instruct',
    org: 'Qwen',
    kind: 'code',
    downloadGb: 4.7,
    memoryGb: 6.2,
  },
  {
    id: 'bartowski/Mistral-7B-Instruct-v0.3-GGUF',
    name: 'Mistral 7B Instruct v0.3',
    org: 'mistralai',
    kind: 'chat',
    downloadGb: 4.4,
    memoryGb: 5.9,
  },
  {
    id: 'bartowski/Phi-3.5-mini-instruct-GGUF',
    name: 'Phi-3.5 mini instruct',
    org: 'microsoft',
    kind: 'chat',
    downloadGb: 2.4,
    memoryGb: 3.9,
  },
].map((m) => ({
  ...m,
  kind: m.kind as ModelKind,
  kindLabel: KIND_LABEL[m.kind as ModelKind],
  source: 'HuggingFace' as const,
  format: 'GGUF' as const,
  downloads: 0,
  href: `/models/huggingface/${encodeURIComponent(m.id)}`,
  installable: true,
}))

/** The /models catalog: hand-picked models, then the most downloaded GGUF and image models. */
export async function loadCatalog(): Promise<{ models: CatalogModel[]; failed: string[] }> {
  const failed: string[] = []
  const [hf, civitai] = await Promise.all([
    fetchHuggingFaceModels({
      filter: 'gguf',
      pipeline_tag: 'text-generation',
      sort: 'downloads',
      direction: -1,
      limit: 40,
    }).catch((error: unknown) => {
      console.error('[models] HuggingFace fetch failed:', error)
      failed.push('HuggingFace')
      return null
    }),
    fetchCivitAIModels({ types: ['Checkpoint'], sort: 'Most Downloaded', limit: 24 }).catch((error: unknown) => {
      console.error('[models] CivitAI fetch failed:', error)
      failed.push('CivitAI')
      return null
    }),
  ])
  // Hand-picked models first, then the most downloaded, without repeats.
  const featuredIds = new Set(FEATURED_MODELS.map((m) => m.id))
  const models = [
    ...FEATURED_MODELS,
    ...(hf?.items ?? []).filter((m) => !m.nsfw && !featuredIds.has(m.id)).map(fromHuggingFace),
    ...(civitai?.items ?? []).filter((m) => !m.nsfw).map(fromCivitAI),
  ]
  return { models, failed }
}

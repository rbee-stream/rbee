// The models of /models: only those that a hive can install, each with the size of the file that is recommended.
import { isSupported, memoryForGb, obstacleTo, pickGgufFile } from './gguf'
import { fetchGgufFiles, fetchModels, type HuggingFaceModel, modelsUrl } from './huggingface'
import { EVERYTHING } from './huggingface-search'

export type ModelKind = 'chat' | 'code'

export interface CatalogEntry {
  id: string
  name: string
  org: string
  kind: ModelKind
  gated: boolean
}

export interface CatalogModel extends CatalogEntry {
  /** Absent when the files could not be loaded */
  size?: {
    /** Path of the recommended file */
    file: string
    bytes: number
    memoryGb: number
    /** Of the smallest file */
    leastMemoryGb: number
  }
}

export const KIND_LABEL: Record<ModelKind, string> = { chat: 'Chat', code: 'Code' }

export const modelHref = (id: string) => `/models/huggingface/${encodeURIComponent(id)}`

/** Hand-picked repositories that are not gated and have whole files of an architecture that the worker runs. */
export const FEATURED_MODELS: CatalogEntry[] = [
  {
    id: 'bartowski/Meta-Llama-3.1-8B-Instruct-GGUF',
    name: 'Llama 3.1 8B Instruct',
    org: 'meta-llama',
    kind: 'chat',
    gated: false,
  },
  {
    id: 'Qwen/Qwen2.5-Coder-7B-Instruct-GGUF',
    name: 'Qwen2.5 Coder 7B Instruct',
    org: 'Qwen',
    kind: 'code',
    gated: false,
  },
  {
    id: 'bartowski/Mistral-7B-Instruct-v0.3-GGUF',
    name: 'Mistral 7B Instruct v0.3',
    org: 'mistralai',
    kind: 'chat',
    gated: false,
  },
  {
    id: 'bartowski/Phi-3.5-mini-instruct-GGUF',
    name: 'Phi-3.5 mini instruct',
    org: 'microsoft',
    kind: 'chat',
    gated: false,
  },
]

function toEntry({ id, repo, author, gated }: HuggingFaceModel): CatalogEntry {
  const name = repo.replace(/-GGUF$/i, '').replace(/[-_]/g, ' ')
  return { id, name, org: author, kind: /code/i.test(repo) ? 'code' : 'chat', gated }
}

/** The entry with its size, or null when no hive can install it */
async function withSize(entry: CatalogEntry): Promise<CatalogModel | null> {
  const files = await fetchGgufFiles(entry.id).catch((error: unknown) => {
    console.error(`[models] files of ${entry.id}:`, error)
    return null
  })
  if (!files) return entry
  const file = pickGgufFile(files.whole)
  const smallest = files.whole[0]
  if (obstacleTo(undefined, files) || !file || !smallest) return null
  return {
    ...entry,
    size: { file: file.path, bytes: file.size, memoryGb: memoryForGb(file), leastMemoryGb: memoryForGb(smallest) },
  }
}

/** Each model costs a request for its files, and a Worker may make only so many for one page. */
const MOST_POPULAR = 24

export interface Catalog {
  /** Hand-picked models, then the most downloaded */
  models: CatalogModel[]
  /** The most downloaded are missing. */
  failed: boolean
  /** Whether something is missing that may be there a minute later */
  incomplete: boolean
}

export async function loadCatalog(): Promise<Catalog> {
  const popular = await fetchModels(modelsUrl(EVERYTHING, 100)).catch((error: unknown) => {
    console.error('[models]', error)
    return null
  })
  const featured = new Set(FEATURED_MODELS.map((model) => model.id))
  const runs = (model: HuggingFaceModel) => model.architecture !== undefined && isSupported(model.architecture)
  const found = (popular?.models ?? []).filter((model) => runs(model) && !model.adult && !featured.has(model.id))
  const entries = [...FEATURED_MODELS, ...found.slice(0, MOST_POPULAR).map(toEntry)]
  const models = (await Promise.all(entries.map(withSize))).filter((model) => model !== null)
  const failed = popular === null
  return { models, failed, incomplete: failed || models.some((model) => !model.size) }
}

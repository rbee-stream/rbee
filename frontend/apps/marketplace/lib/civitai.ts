// The image models of CivitAI, through its public API. rbee does not run them yet; the site only shows them.
import { CIVITAI_URL } from './constants'
import { fetchUpstream, nullIfMissing } from './upstream'

export interface CivitAIFile {
  id: number
  name: string
  sizeKB: number
  primary?: boolean
  downloadUrl?: string
}

export interface CivitAIImage {
  url: string
  /** Bit flags; 1 is safe for everybody */
  nsfwLevel: number
  width: number
  height: number
}

export interface CivitAIVersion {
  id: number
  name: string
  baseModel?: string
  description?: string
  createdAt: string
  updatedAt: string
  publishedAt?: string
  trainedWords?: string[]
  downloadUrl?: string
  stats?: { downloadCount: number; ratingCount: number; rating: number; thumbsUpCount: number }
  files?: CivitAIFile[]
  images?: CivitAIImage[]
}

export interface CivitAIModel {
  id: number
  name: string
  type: string
  description?: string
  nsfw: boolean
  allowCommercialUse?: string[]
  creator?: { username: string }
  tags?: string[]
  stats?: {
    downloadCount: number
    favoriteCount: number
    thumbsUpCount: number
    commentCount: number
    ratingCount: number
    rating: number
  }
  modelVersions?: CivitAIVersion[]
}

export interface CivitAISearch {
  query?: string
  sort?: string
  types?: string[]
  baseModels?: string[]
}

function get(path: string): Promise<Response> {
  const key = process.env.CIVITAI_API_KEY
  return fetchUpstream('CivitAI', `${CIVITAI_URL}/api/v1/${path}`, key ? { authorization: `Bearer ${key}` } : {})
}

export async function fetchCivitAIModels(search: CivitAISearch): Promise<{ models: CivitAIModel[]; total?: number }> {
  const params = new URLSearchParams({ limit: '50' })
  if (search.query) params.set('query', search.query)
  if (search.sort) params.set('sort', search.sort)
  for (const type of search.types ?? ['Checkpoint', 'LORA']) params.append('types', type)
  for (const base of search.baseModels ?? []) params.append('baseModels', base)
  const answer = (await (await get(`models?${params}`)).json()) as {
    items?: CivitAIModel[]
    metadata?: { totalItems?: number }
  }
  const total = answer.metadata?.totalItems
  return { models: answer.items ?? [], ...(total !== undefined && { total }) }
}

/** With every version and file */
export async function fetchCivitAIModel(id: number): Promise<CivitAIModel> {
  return (await get(`models/${id}`)).json()
}

/** The file that a version offers first */
export function mainFile(version: CivitAIVersion | undefined): CivitAIFile | undefined {
  return version?.files?.find((file) => file.primary) ?? version?.files?.[0]
}

/** The number at the start of the slug of a model page ("4384" or "4384-dreamshaper"), or null */
export function civitaiId(slug: string): number | null {
  const id = slug.match(/^(\d+)(?:-.*)?$/)?.[1]
  return id ? Number(id) : null
}

/** The model of a page, or null when there is none. An outage is an error. */
export async function loadCivitAIModel(slug: string): Promise<CivitAIModel | null> {
  const id = civitaiId(slug)
  return id === null ? null : fetchCivitAIModel(id).catch(nullIfMissing)
}

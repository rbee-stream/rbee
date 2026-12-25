// The models of HuggingFace, through its public API. The list is read in the browser, model pages on the server.
import { HUGGINGFACE_URL } from './constants'
import { type GgufFiles, ggufFilesOf } from './gguf'
import type { HuggingFaceSearch, HuggingFaceSort } from './huggingface-search'
import { fetchUpstream, isMissing, nullIfMissing } from './upstream'

export interface HuggingFaceModel {
  /** "org/repo" */
  id: string
  author: string
  repo: string
  url: string
  downloads: number
  likes: number
  tags: string[]
  /** Its terms have to be accepted on HuggingFace before a download */
  gated: boolean
  adult: boolean
  // What HuggingFace does not tell is absent.
  /** Of its GGUF files */
  architecture?: string
  /** "text-generation" */
  task?: string
  library?: string
  license?: string
  sha?: string
  createdAt?: string
  updatedAt?: string
}

/** The fields that are read of an answer of the API */
interface ApiModel {
  id: string
  author?: string
  downloads?: number
  likes?: number
  tags?: string[]
  gated?: false | 'auto' | 'manual'
  gguf?: { architecture?: string }
  pipeline_tag?: string
  library_name?: string
  sha?: string
  createdAt?: string
  lastModified?: string
}

function toModel(model: ApiModel): HuggingFaceModel {
  const [owner = '', repo = model.id] = model.id.split('/')
  const tags = model.tags ?? []
  const license = tags.find((tag) => tag.startsWith('license:'))?.slice('license:'.length)
  return {
    id: model.id,
    author: model.author ?? owner,
    repo,
    url: `${HUGGINGFACE_URL}/${model.id}`,
    downloads: model.downloads ?? 0,
    likes: model.likes ?? 0,
    tags,
    gated: Boolean(model.gated),
    adult: tags.includes('not-for-all-audiences'),
    ...(model.gguf?.architecture && { architecture: model.gguf.architecture }),
    ...(model.pipeline_tag && { task: model.pipeline_tag }),
    ...(model.library_name && { library: model.library_name }),
    ...(license && { license }),
    ...(model.sha && { sha: model.sha }),
    ...(model.createdAt && { createdAt: model.createdAt }),
    ...(model.lastModified && { updatedAt: model.lastModified }),
  }
}

const API_SORT: Record<HuggingFaceSort, string> = {
  trending: 'trendingScore',
  downloads: 'downloads',
  likes: 'likes',
  updated: 'lastModified',
  created: 'createdAt',
}

const LIST_FIELDS = ['author', 'downloads', 'likes', 'tags', 'gated', 'gguf', 'pipeline_tag']

/** Address of the first page of a search. Only repositories with GGUF files are asked for. */
export function modelsUrl({ search, sort, languages }: HuggingFaceSearch, limit = 50): string {
  const words = search.trim()
  const params = new URLSearchParams({ sort: API_SORT[sort], limit: String(limit) })
  // A repository must have all of these tags. The API ignores `language=`.
  for (const tag of ['gguf', ...languages]) params.append('filter', tag)
  if (words) params.set('search', words)
  // Without words most GGUF files are for speech and images. With words this would hide models that are asked for:
  // Gemma 3 is tagged image-text-to-text, and many repositories have no such tag.
  else params.set('pipeline_tag', 'text-generation')
  for (const field of LIST_FIELDS) params.append('expand[]', field)
  return `${HUGGINGFACE_URL}/api/models?${params}`
}

/** The address behind rel="next" in a Link header */
export function nextPage(headers: Headers): string | undefined {
  return headers.get('link')?.match(/<([^>]+)>;\s*rel="next"/)?.[1]
}

/** A page of models, and the address of the next one if there is one */
export async function fetchModels(url: string): Promise<{ models: HuggingFaceModel[]; next?: string }> {
  const response = await fetchUpstream('HuggingFace', url)
  const next = nextPage(response.headers)
  return { models: ((await response.json()) as ApiModel[]).map(toModel), ...(next && { next }) }
}

export async function fetchModel(id: string): Promise<HuggingFaceModel> {
  const response = await fetchUpstream('HuggingFace', `${HUGGINGFACE_URL}/api/models/${id}`)
  return toModel((await response.json()) as ApiModel)
}

/** The model card. null: there is none, or it can not be read without an account. undefined: it could not be loaded. */
export async function fetchReadme(id: string): Promise<string | null | undefined> {
  try {
    return await (await fetchUpstream('HuggingFace', `${HUGGINGFACE_URL}/${id}/raw/main/README.md`)).text()
  } catch (error) {
    if (isMissing(error)) return null
    console.error(`[HuggingFace] README of ${id}:`, error)
    return undefined
  }
}

export async function fetchGgufFiles(id: string): Promise<GgufFiles> {
  const files: { path: string; size: number }[] = []
  let url: string | undefined = `${HUGGINGFACE_URL}/api/models/${id}/tree/main?recursive=true`
  while (url) {
    const response = await fetchUpstream('HuggingFace', url)
    files.push(...((await response.json()) as typeof files))
    url = nextPage(response.headers)
  }
  return ggufFilesOf(files)
}

/** "org/repo" from the slug of a model page, or null when it is no such name */
export function huggingFaceId(slug: string): string | null {
  try {
    const id = decodeURIComponent(slug)
    return /^\w[\w.-]*\/\w[\w.-]*$/.test(id) ? id : null
  } catch {
    return null
  }
}

/** The model of a page, or null when there is none. An outage is an error. */
export async function loadModel(slug: string): Promise<HuggingFaceModel | null> {
  const id = huggingFaceId(slug)
  return id ? fetchModel(id).catch(nullIfMissing) : null
}

/** A README without the metadata that HuggingFace keeps in front of it, between two lines of only `---` */
export const withoutFrontMatter = (readme: string) =>
  readme.replace(/^---[ \t]*\r?\n(?:.*\r?\n)*?---[ \t]*(?:\r?\n|$)/, '')

export interface ModelPage {
  model: HuggingFaceModel
  /** Without front matter. Absent when there is none, or it could not be loaded */
  readme?: string
  /** null when they could not be loaded */
  files: GgufFiles | null
  /** Whether something is missing that may be there a minute later */
  incomplete: boolean
}

/** All that a model page shows, or null when there is no such model */
export async function loadModelPage(slug: string): Promise<ModelPage | null> {
  const model = await loadModel(slug)
  if (!model) return null
  const [readme, files] = await Promise.all([
    fetchReadme(model.id),
    fetchGgufFiles(model.id).catch((error: unknown) => {
      console.error(`[HuggingFace] files of ${model.id}:`, error)
      return null
    }),
  ])
  const text = readme && withoutFrontMatter(readme).trim()
  return { model, files, incomplete: files === null || readme === undefined, ...(text && { readme: text }) }
}

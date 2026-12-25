// The title and description of each page that has its own Markdown, for its metadata and for the Markdown.
import { modelHref } from './catalog'
import type { CivitAIModel } from './civitai'
import type { HuggingFaceModel } from './huggingface'
import { type OgImage, snippet } from './seo'
import type { SiteWorker } from './workers'

export interface PageInfo {
  title: string
  description: string
  /** Path of the page, starting with "/" */
  path: string
  image: OgImage
}

export const MODELS_PAGE: PageInfo = {
  title: 'Models',
  description:
    'Chat and code models from HuggingFace that rbee stream can run, checked against your own GPUs. Install them on your machines from here.',
  path: '/models',
  image: 'models',
}

export const HUGGINGFACE_PAGE: PageInfo = {
  title: 'HuggingFace models',
  description:
    'Search the models in GGUF format on HuggingFace, see which ones rbee stream can run, and install one on your own machines.',
  path: '/models/huggingface',
  image: 'models',
}

export const CIVITAI_PAGE: PageInfo = {
  title: 'CivitAI models',
  description:
    'Browse the most downloaded Stable Diffusion checkpoints from CivitAI, with their versions, files and sample images.',
  path: '/models/civitai',
  image: 'model-image',
}

export const WORKERS_PAGE: PageInfo = {
  title: 'Workers',
  description:
    'Workers are the programs that run models on your machines. A hive installs the one for your device by itself: CUDA, Metal or CPU.',
  path: '/workers',
  image: 'workers',
}

/** "Run X locally" is how people search for this; long repo names lose "-GGUF", then "locally". */
function runTitle(repo: string): string {
  const name = repo.replace(/[-_]GGUF$/i, '')
  const full = `Run ${name} locally`
  return full.length <= 60 ? full : `Run ${name}`
}

export function huggingFaceModelPage({ id, repo, author, downloads, tags }: HuggingFaceModel): PageInfo {
  const gguf = tags.includes('gguf')
  return {
    title: gguf ? runTitle(repo) : repo,
    description: snippet(
      `${repo} by ${author}, ${downloads.toLocaleString('en-US')} downloads on HuggingFace. ` +
        (gguf
          ? 'See its GGUF files, the memory each needs, and whether rbee stream can run it.'
          : 'Its model card and details.'),
    ),
    path: modelHref(id),
    image: gguf ? 'model-text' : 'models',
  }
}

export function civitAIModelPage({ id, name, stats, modelVersions }: CivitAIModel): PageInfo {
  // Built from the stats: creators' own descriptions are often promotion for their other models.
  const base = modelVersions?.[0]?.baseModel
  return {
    title: `${name}: image model`,
    description: snippet(
      `${name}, ${base ? `a ${base} image model` : 'an image model'} with ` +
        `${(stats?.downloadCount ?? 0).toLocaleString('en-US')} downloads on CivitAI. See its versions, files and sample images.`,
    ),
    path: `/models/civitai/${id}`,
    // The share card is ours, not the model's first preview image, which may be NSFW.
    image: 'model-image',
  }
}

export const workerPage = ({ id, name, description }: SiteWorker): PageInfo => ({
  title: name,
  description: snippet(description),
  path: `/workers/${id}`,
  image: 'workers',
})

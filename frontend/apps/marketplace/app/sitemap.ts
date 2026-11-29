// The pages worth finding from search: the fixed pages, the featured and most-downloaded GGUF
// models, and every worker. Model detail pages exist for any HuggingFace or CivitAI id; listing
// the popular ones is enough for search engines to find the rest through links.
import { fetchGWCWorkers, fetchHuggingFaceModels } from '@rbee/marketplace-core'
import type { MetadataRoute } from 'next'
import { FEATURED_MODELS } from '@/lib/catalog'
import { SITE } from '@/lib/seo'

export const revalidate = 86400

export default async function sitemap(): Promise<MetadataRoute.Sitemap> {
  const now = new Date()
  const page = (path: string, priority: number, changeFrequency: 'daily' | 'weekly' | 'monthly') => ({
    url: `${SITE.url}${path}`,
    lastModified: now,
    changeFrequency,
    priority,
  })

  const [hf, workers] = await Promise.all([
    fetchHuggingFaceModels({
      filter: 'gguf',
      pipeline_tag: 'text-generation',
      sort: 'downloads',
      direction: -1,
      limit: 100,
    })
      .then((r) => r.items.filter((m) => !m.nsfw))
      .catch(() => []),
    fetchGWCWorkers({ limit: 50 }).catch(() => []),
  ])

  const modelIds = [...new Set([...FEATURED_MODELS.map((m) => m.id), ...hf.map((m) => m.id)])]

  return [
    page('/', 1, 'weekly'),
    page('/models', 0.9, 'daily'),
    page('/connect', 0.8, 'monthly'),
    page('/workers', 0.7, 'weekly'),
    page('/models/huggingface', 0.6, 'daily'),
    page('/models/civitai', 0.5, 'daily'),
    ...modelIds.map((id) => page(`/models/huggingface/${encodeURIComponent(id)}`, 0.6, 'weekly')),
    ...workers.map((w) => page(`/workers/${encodeURIComponent(w.id)}`, 0.5, 'weekly')),
  ]
}

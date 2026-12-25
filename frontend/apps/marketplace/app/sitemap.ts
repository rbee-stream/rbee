// The pages worth finding from search: the fixed pages, every model the /models catalog shows, and
// every worker. Model detail pages exist for any HuggingFace or CivitAI id, but the sitemap lists
// only pages the site itself links to, so none of them is an orphan.
import type { MetadataRoute } from 'next'
import { loadCatalog } from '@/lib/catalog'
import { SITE } from '@/lib/seo'
import { WORKERS } from '@/lib/workers'

export const revalidate = 86400

export default async function sitemap(): Promise<MetadataRoute.Sitemap> {
  const now = new Date()
  const page = (path: string, priority: number, changeFrequency: 'daily' | 'weekly' | 'monthly') => ({
    url: `${SITE.url}${path}`,
    lastModified: now,
    changeFrequency,
    priority,
  })

  const { models } = await loadCatalog()

  return [
    page('/', 1, 'weekly'),
    page('/models', 0.9, 'daily'),
    page('/connect', 0.8, 'monthly'),
    page('/workers', 0.7, 'weekly'),
    page('/models/huggingface', 0.6, 'daily'),
    page('/models/civitai', 0.5, 'daily'),
    ...[...new Set(models.map((m) => m.href))].map((href) =>
      page(href, href.startsWith('/models/huggingface/') ? 0.6 : 0.5, 'weekly'),
    ),
    ...WORKERS.map((w) => page(`/workers/${w.id}`, 0.5, 'weekly')),
  ]
}

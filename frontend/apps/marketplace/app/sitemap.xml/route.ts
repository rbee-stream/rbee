// The pages worth finding from search: the fixed pages, every model the /models catalog shows, and
// every worker. Model detail pages exist for any HuggingFace or CivitAI id, but the sitemap lists
// only what the site offers itself.
// Not the sitemap.ts of Next: that can only list pages, and a search engine must get a 503 when models are missing.
import { loadCatalog, modelHref } from '@/lib/catalog'
import { SITE } from '@/lib/seo'
import { UpstreamError, unavailable } from '@/lib/upstream'
import { WORKERS } from '@/lib/workers'

// Not made at build time, when HuggingFace may not answer.
export const dynamic = 'force-dynamic'

export async function GET(): Promise<Response> {
  const { models, failed } = await loadCatalog()
  if (failed) return unavailable(new UpstreamError('HuggingFace'))

  const now = new Date().toISOString()
  // The paths have no character that XML reads as its own.
  const page = (path: string, priority: number, changeFrequency: 'daily' | 'weekly' | 'monthly') =>
    `<url><loc>${SITE.url}${path}</loc><lastmod>${now}</lastmod><changefreq>${changeFrequency}</changefreq><priority>${priority}</priority></url>`
  const pages = [
    page('/', 1, 'weekly'),
    page('/models', 0.9, 'daily'),
    page('/connect', 0.8, 'monthly'),
    page('/workers', 0.7, 'weekly'),
    page('/models/huggingface', 0.6, 'daily'),
    page('/models/civitai', 0.5, 'daily'),
    ...models.map((model) => page(modelHref(model.id), 0.6, 'weekly')),
    ...WORKERS.map((w) => page(`/workers/${w.id}`, 0.5, 'weekly')),
  ]
  const text = [
    '<?xml version="1.0" encoding="UTF-8"?>',
    '<urlset xmlns="http://www.sitemaps.org/schemas/sitemap/0.9">',
    ...pages,
    '</urlset>',
    '',
  ].join('\n')
  return new Response(text, { headers: { 'content-type': 'application/xml' } })
}

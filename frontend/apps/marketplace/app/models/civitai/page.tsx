import type { Metadata } from 'next'
import { CivitAIFilterBar } from '@/components/filters/CivitAIFilterBar'
import { ModelCardVertical } from '@/components/models/ModelCardVertical'
import { fetchCivitAIModels, mainFile } from '@/lib/civitai'
import { civitaiImage } from '@/lib/civitai-image'
import { formatBytes } from '@/lib/format'
import { CIVITAI_PAGE } from '@/lib/pages'
import { pageMetadata } from '@/lib/seo'

export const metadata: Metadata = pageMetadata(CIVITAI_PAGE)

/** The beginning of a description without its HTML */
const plain = (html = '') =>
  html
    .replace(/<[^>]*>/g, ' ')
    .replace(/\s+/g, ' ')
    .trim()
    .slice(0, 200)

export default async function CivitAIModelsPage({
  searchParams,
}: {
  searchParams: Promise<{ query?: string; sort?: string; types?: string; baseModels?: string }>
}) {
  const { query, sort = 'Most Downloaded', types, baseModels } = await searchParams
  const { models, total } = await fetchCivitAIModels({
    ...(query && { query }),
    sort,
    ...(types && { types: types.split(',') }),
    ...(baseModels && { baseModels: baseModels.split(',') }),
  })

  return (
    <div className="container mx-auto py-8">
      <div className="space-y-4 mb-8">
        <div className="space-y-2">
          <h1 className="text-2xl font-semibold tracking-tight text-card-foreground md:text-3xl">CivitAI Models</h1>
          <p className="text-xs text-muted-foreground">
            Browse image generation models from CivitAI. rbee stream can’t run image models yet.
          </p>
        </div>
        <CivitAIFilterBar searchValue={query ?? ''} typeValue={types} sortValue={sort} />
      </div>

      <div className="space-y-4">
        <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-3 xl:grid-cols-4 gap-6">
          {models.map((model) => {
            const version = model.modelVersions?.[0]
            const file = mainFile(version)
            const image = version?.images?.[0]
            return (
              <ModelCardVertical
                key={model.id}
                href={`/models/civitai/${model.id}`}
                model={{
                  id: String(model.id),
                  name: model.name,
                  description: plain(model.description),
                  ...(model.creator && { author: model.creator.username }),
                  ...(image && { imageUrl: civitaiImage(image.url, 450) }),
                  tags: model.tags?.slice(0, 3) ?? [],
                  downloads: model.stats?.downloadCount ?? 0,
                  likes: model.stats?.favoriteCount ?? 0,
                  size: file ? formatBytes(file.sizeKB * 1024) : model.type,
                }}
              />
            )
          })}
        </div>
        <div className="text-center text-sm text-muted-foreground">
          Showing {models.length} models
          {total !== undefined && ` of ${total.toLocaleString('en-US')}`}
        </div>
      </div>
    </div>
  )
}

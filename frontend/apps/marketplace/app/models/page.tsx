// /models: one catalog across HuggingFace (GGUF chat and code models) and CivitAI (image checkpoints).
import { fetchCivitAIModels, fetchHuggingFaceModels } from '@rbee/marketplace-core'
import type { Metadata } from 'next'
import { ModelCatalog } from '@/components/site/ModelCatalog'
import { type CatalogModel, FEATURED_MODELS, fromCivitAI, fromHuggingFace } from '@/lib/catalog'
import { pageMetadata } from '@/lib/seo'

export const revalidate = 3600

export const metadata: Metadata = pageMetadata({
  title: 'Models',
  description:
    'Chat, code and image models from HuggingFace and CivitAI, checked against your own GPUs. Install GGUF models on your machines in one click.',
  path: '/models',
  image: 'models',
})

async function loadCatalog(): Promise<{ models: CatalogModel[]; failed: string[] }> {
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

const TYPES = ['all', 'chat', 'code', 'image'] as const
type CatalogType = (typeof TYPES)[number]

export default async function ModelsPage({ searchParams }: { searchParams: Promise<{ type?: string }> }) {
  const [{ models, failed }, { type }] = await Promise.all([loadCatalog(), searchParams])
  const initialType: CatalogType = TYPES.includes(type as CatalogType) ? (type as CatalogType) : 'all'

  return (
    <div className="mx-auto flex max-w-7xl flex-col gap-7 px-4 pt-12 pb-20 sm:px-8">
      <div className="flex flex-col gap-2">
        <h1 className="text-4xl font-semibold tracking-[-0.025em]">Models</h1>
        <p className="text-[17px] text-muted-foreground">
          From HuggingFace and CivitAI, checked against the GPUs you’ve connected.
        </p>
      </div>
      {failed.length > 0 && (
        <p className="rounded border border-[#5c4614] bg-[#2d2410] px-4 py-3 text-sm text-amber-200">
          Couldn’t reach {failed.join(' and ')} just now, so some models are missing. Try again in a minute.
        </p>
      )}
      <ModelCatalog models={models} initialType={initialType} />
    </div>
  )
}

import type { Metadata } from 'next'
import { ModelCatalog } from '@/components/site/ModelCatalog'
import { loadCatalog } from '@/lib/catalog'
import { pageMetadata } from '@/lib/seo'
import { INCOMPLETE } from '@/lib/upstream'

export const revalidate = 3600

export const metadata: Metadata = pageMetadata({
  title: 'Models',
  description:
    'Chat and code models from HuggingFace that rbee stream can run, checked against your own GPUs. Install them on your machines from here.',
  path: '/models',
  image: 'models',
})

const TYPES = ['all', 'chat', 'code'] as const
type CatalogType = (typeof TYPES)[number]

export default async function ModelsPage({ searchParams }: { searchParams: Promise<{ type?: string }> }) {
  const [{ models, failed }, { type }] = await Promise.all([loadCatalog(), searchParams])
  const initialType: CatalogType = TYPES.includes(type as CatalogType) ? (type as CatalogType) : 'all'

  return (
    <div className="mx-auto flex max-w-7xl flex-col gap-7 px-4 pt-12 pb-20 sm:px-8">
      <div className="flex flex-col gap-2">
        <h1 className="text-4xl font-semibold tracking-[-0.025em]">Models</h1>
        <p className="text-[17px] text-muted-foreground">
          From HuggingFace, in a format rbee runs, checked against the GPUs you’ve connected.
        </p>
      </div>
      {(failed || models.some((model) => !model.size)) && <span hidden data-upstream={INCOMPLETE} />}
      {failed && (
        <p className="rounded border border-[#5c4614] bg-[#2d2410] px-4 py-3 text-sm text-amber-200">
          Couldn’t reach HuggingFace just now, so some models are missing. Try again in a minute.
        </p>
      )}
      <ModelCatalog models={models} initialType={initialType} />
    </div>
  )
}

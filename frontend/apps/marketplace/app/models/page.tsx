import type { Metadata } from 'next'
import { ModelCatalog } from '@/components/site/ModelCatalog'
import { loadCatalog } from '@/lib/catalog'
import { MODELS_PAGE } from '@/lib/pages'
import { pageMetadata } from '@/lib/seo'
import { INCOMPLETE } from '@/lib/upstream'

export const metadata: Metadata = pageMetadata(MODELS_PAGE)

// Not made at build time, when HuggingFace may not answer. The Worker keeps it for the next visitors.
export const dynamic = 'force-dynamic'

export default async function ModelsPage() {
  const { models, failed, incomplete } = await loadCatalog()

  return (
    <div className="mx-auto flex max-w-7xl flex-col gap-7 px-4 pt-12 pb-20 sm:px-8">
      <div className="flex flex-col gap-2">
        <h1 className="text-4xl font-semibold tracking-[-0.025em]">Models</h1>
        <p className="text-[17px] text-muted-foreground">
          From HuggingFace, in a format rbee stream runs, checked against the GPUs you’ve connected.
        </p>
      </div>
      {incomplete && <span hidden data-upstream={INCOMPLETE} />}
      {failed && (
        <p className="rounded border border-[#5c4614] bg-[#2d2410] px-4 py-3 text-sm text-amber-200">
          Couldn’t reach HuggingFace just now, so some models are missing. Try again in a minute.
        </p>
      )}
      <ModelCatalog models={models} />
    </div>
  )
}

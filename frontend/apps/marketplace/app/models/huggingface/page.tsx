import type { Metadata } from 'next'
import { Suspense } from 'react'
import { HuggingFaceBrowser } from '@/components/models/HuggingFaceBrowser'
import { SUPPORTED_FAMILIES } from '@/lib/gguf'
import { HUGGINGFACE_PAGE } from '@/lib/pages'
import { pageMetadata } from '@/lib/seo'

export const metadata: Metadata = pageMetadata(HUGGINGFACE_PAGE)

export default function HuggingFaceModelsPage() {
  return (
    <div className="container mx-auto space-y-8 py-8">
      <div className="space-y-2">
        <h1 className="text-2xl font-semibold tracking-tight md:text-3xl">HuggingFace models</h1>
        <p className="text-sm text-muted-foreground">
          Repositories with GGUF files, the format that rbee installs. It runs {SUPPORTED_FAMILIES}.
        </p>
      </div>
      {/* The search is in the address, which is known only in the browser. */}
      <Suspense>
        <HuggingFaceBrowser />
      </Suspense>
    </div>
  )
}

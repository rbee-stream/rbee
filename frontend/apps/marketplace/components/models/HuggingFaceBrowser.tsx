'use client'

import { useSearchParams } from 'next/navigation'
import { useEffect, useState } from 'react'
import { HuggingFaceFilterBar } from '@/components/filters/HuggingFaceFilterBar'
import { modelHref } from '@/lib/catalog'
import { isSupported } from '@/lib/gguf'
import { fetchModels, type HuggingFaceModel, modelsUrl } from '@/lib/huggingface'
import { readSearch, writeSearch } from '@/lib/huggingface-search'
import { HFModelListCard } from './HFModelListCard'

const notesOf = (model: HuggingFaceModel) => [
  ...(model.gated ? ['Gated'] : []),
  ...(model.adult ? ['Adult'] : []),
  ...(isSupported(model.architecture) ? [] : [`rbee stream can’t run ${model.architecture}`]),
]

const BUTTON = 'min-h-11 rounded border border-input px-4.5 hover:border-amber-400'

/** The models of one search, page after page */
function Results({ firstPage }: { firstPage: string }) {
  const [models, setModels] = useState<HuggingFaceModel[]>([])
  const [next, setNext] = useState<string>()
  const [state, setState] = useState<'loading' | 'ready' | 'failed'>('loading')
  const [request, setRequest] = useState({ url: firstPage })

  useEffect(() => {
    let current = true
    setState('loading')
    fetchModels(request.url).then(
      (page) => {
        if (!current) return
        // The order can change between two pages.
        setModels((shown) => [...shown, ...page.models.filter(({ id }) => !shown.some((model) => model.id === id))])
        setNext(page.next)
        setState('ready')
      },
      (error) => {
        console.error('[HuggingFace]', error)
        if (current) setState('failed')
      },
    )
    return () => {
      current = false
    }
  }, [request])

  return (
    <div className="space-y-6">
      <div className="grid grid-cols-1 gap-3 md:grid-cols-2 xl:grid-cols-3">
        {models.map((model) => (
          <HFModelListCard
            key={model.id}
            href={modelHref(model.id)}
            model={{ ...model, name: model.repo, notes: notesOf(model) }}
          />
        ))}
      </div>
      <div className="flex flex-col items-center gap-3 text-sm text-muted-foreground">
        {state === 'loading' && <p>Loading models…</p>}
        {state === 'failed' && (
          <>
            <p role="alert">Could not load models from HuggingFace.</p>
            <button type="button" onClick={() => setRequest({ ...request })} className={BUTTON}>
              Try again
            </button>
          </>
        )}
        {state === 'ready' && models.length === 0 && <p>No models found. Try other words or fewer filters.</p>}
        {state === 'ready' && models.length > 0 && <p>{models.length} models</p>}
        {state === 'ready' && next && (
          <button type="button" onClick={() => setRequest({ url: next })} className={BUTTON}>
            Load more
          </button>
        )}
      </div>
    </div>
  )
}

export function HuggingFaceBrowser() {
  const search = readSearch(useSearchParams())
  const firstPage = modelsUrl(search)
  return (
    <div className="space-y-8">
      <HuggingFaceFilterBar
        search={search}
        // Not router.push: that changes the address only after a request to the server, and a second change made
        // meanwhile would start from the old search. Next tells useSearchParams about pushState at once.
        onChange={(changed) => window.history.pushState(null, '', `/models/huggingface${writeSearch(changed)}`)}
      />
      <Results key={firstPage} firstPage={firstPage} />
    </div>
  )
}

'use client'

// TEAM-476: HuggingFace models page - CARD presentation
// TEAM-477: Added MVP compatibility banner
// TEAM-478: Redesigned to card layout (2 columns)
// TEAM-478: Added clickable cards linking to detail pages
// TEAM-481: Refactored to use reusable HFModelListCard component
// TEAM-505: Redesigned with sidebar filters (inspired by HuggingFace official site)
// TEAM-502: Updated to use HFFilterSidebar (worker-driven filters)
// TEAM_520: Inlined HuggingFaceSidebarFilters so the page stays canonical

import type { MarketplaceModel } from '@rbee/marketplace-core'
import { fetchHuggingFaceModels } from '@rbee/marketplace-core'
import { HFModelListCard } from '@rbee/ui/marketplace'
import {
  type HFFilterOptions,
  HFFilterSidebar,
  type HFFilterState,
  type HFFilterWorker,
} from '@rbee/ui/marketplace/organisms/HFFilterSidebar'
import { DevelopmentBanner } from '@rbee/ui/molecules'
import { useEffect, useState } from 'react'
import { buildHuggingFaceParamsFromFilters } from '@/lib/buildHuggingFaceParams'
import { WORKERS } from '@/lib/workers'

function createInitialFilters(): HFFilterState {
  return {
    workers: [],
    tasks: [],
    libraries: [],
    formats: [],
    languages: [],
    licenses: [],
    minParameters: undefined,
    maxParameters: undefined,
    sort: 'downloads',
    direction: -1,
  }
}

function buildFilterOptions(workers: HFFilterWorker[]): HFFilterOptions {
  const tasks = new Set<string>()
  const libraries = new Set<string>()
  const formats = new Set<string>()
  const languages = new Set<string>()
  const licenses = new Set<string>()

  workers.forEach((worker) => {
    const compat = worker.marketplaceCompatibility?.huggingface
    if (!compat) return

    compat.tasks.forEach((t) => void tasks.add(t))
    compat.libraries.forEach((l) => void libraries.add(l))
    compat.formats.forEach((f) => void formats.add(f))
    compat.languages?.forEach((lang) => void languages.add(lang))
    compat.licenses?.forEach((lic) => void licenses.add(lic))
  })

  return {
    availableWorkers: workers,
    availableTasks: Array.from(tasks),
    availableLibraries: Array.from(libraries),
    availableFormats: Array.from(formats),
    availableLanguages: Array.from(languages),
    availableLicenses: Array.from(licenses),
  }
}

function applyParameterFilter(models: MarketplaceModel[], filters: HFFilterState): MarketplaceModel[] {
  if (filters.minParameters === undefined && filters.maxParameters === undefined) {
    return models
  }

  return models.filter((model) => {
    const match = model.id.match(/(\d+(?:\.\d+)?)b/i)
    if (!match) return true

    const captured = match[1]
    if (!captured) return true

    const paramsB = parseFloat(captured)

    if (filters.minParameters !== undefined && paramsB < filters.minParameters) {
      return false
    }

    if (filters.maxParameters !== undefined && paramsB > filters.maxParameters) {
      return false
    }

    return true
  })
}

const FILTER_OPTIONS = buildFilterOptions(WORKERS)

export const dynamic = 'force-static'

export default function HuggingFaceModelsPage() {
  const [filters, setFilters] = useState<HFFilterState>(createInitialFilters)
  const [searchQuery, setSearchQuery] = useState('')
  const [collapsed, setCollapsed] = useState(false)
  const [models, setModels] = useState<MarketplaceModel[]>([])
  const [loading, setLoading] = useState(false)

  useEffect(() => {
    let cancelled = false

    const run = async () => {
      setLoading(true)
      try {
        const params = buildHuggingFaceParamsFromFilters(filters, searchQuery, WORKERS, 50)
        const response = await fetchHuggingFaceModels(params)
        const items = applyParameterFilter(response.items, filters)
        if (!cancelled) {
          setModels(items)
        }
      } catch (error) {
        console.error('[HuggingFaceModelsPage] Error fetching models:', error)
      } finally {
        if (!cancelled) {
          setLoading(false)
        }
      }
    }

    run()

    return () => {
      cancelled = true
    }
  }, [filters, searchQuery])

  return (
    <>
      <DevelopmentBanner
        variant="mvp"
        message="Marketplace: Worker-driven HuggingFace filters"
        details="Filters are driven by worker compatibility and forwarded directly to HuggingFace."
      />

      <div className="container mx-auto flex gap-8">
        <aside className="shrink-0">
          <HFFilterSidebar
            filters={filters}
            options={FILTER_OPTIONS}
            searchQuery={searchQuery}
            onFiltersChange={setFilters}
            onSearchChange={setSearchQuery}
            collapsed={collapsed}
            onToggleCollapse={() => setCollapsed((prev) => !prev)}
          />
        </aside>

        <section className="flex-1 min-w-0">
          <div className="space-y-6">
            <h1 className="text-2xl font-semibold tracking-tight md:text-3xl">HuggingFace models</h1>
            <div className="flex items-center justify-between">
              <p className="text-sm text-muted-foreground">{loading ? 'Loading models…' : `${models.length} models`}</p>
            </div>

            <div className="grid grid-cols-1 md:grid-cols-2 xl:grid-cols-3 gap-3">
              {models.map((model) => (
                <HFModelListCard
                  key={model.id}
                  href={`/models/huggingface/${encodeURIComponent(model.id)}`}
                  model={{
                    id: model.id,
                    name: model.name,
                    author: model.author,
                    type: model.type,
                    downloads: model.downloads,
                    likes: model.likes,
                  }}
                />
              ))}
            </div>

            {!loading && models.length === 0 && (
              <div className="text-center text-sm text-muted-foreground py-12">
                No models found. Try adjusting your filters.
              </div>
            )}
          </div>
        </section>
      </div>
    </>
  )
}

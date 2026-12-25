'use client'

import { Search } from 'lucide-react'
import Link from 'next/link'
import { useState } from 'react'
import { type CatalogModel, KIND_LABEL, type ModelKind, modelHref } from '@/lib/catalog'
import { formatBytes } from '@/lib/format'
import { useMachines } from '@/lib/useMachines'
import { modelMemory } from '@/lib/workers'

type Tab = 'all' | ModelKind

const TABS: { id: Tab; label: string }[] = [
  { id: 'all', label: 'All' },
  { id: 'chat', label: KIND_LABEL.chat },
  { id: 'code', label: KIND_LABEL.code },
]

type Fit = { label: string; tone: 'good' | 'some' | 'none' | 'unknown' }

const TONE_CLASS: Record<Fit['tone'], string> = {
  good: 'bg-[#0c2a22] text-emerald-300',
  some: 'bg-[#2d2410] text-amber-300',
  none: 'bg-[#2a1414] text-red-300',
  unknown: 'bg-[#1b2433] text-muted-foreground',
}

export function ModelCatalog({ models }: { models: CatalogModel[] }) {
  const [tab, setTab] = useState<Tab>('all')
  const [query, setQuery] = useState('')
  const [fitOnly, setFitOnly] = useState(false)
  const { machines, ready } = useMachines()

  // Memory each online machine can give one model, for those that told it.
  const capacity = ready.flatMap(({ name, snapshot }) => {
    const memory = modelMemory(snapshot?.devices)
    return memory ? [{ name, gb: memory.gb }] : []
  })

  const fitFor = (model: CatalogModel): Fit => {
    const { size } = model
    if (capacity.length === 0 || !size) return { label: '', tone: 'unknown' }
    // The machine gets the best version that fits, so the smallest one decides.
    const fits = capacity.filter((c) => c.gb >= size.leastMemoryGb)
    if (fits.length === capacity.length)
      return {
        label: capacity.length === 1 ? `Fits ${fits[0]?.name}` : `Fits all ${capacity.length} machines`,
        tone: 'good',
      }
    if (fits.length > 0) return { label: `Fits ${fits.map((f) => f.name).join(', ')}`, tone: 'some' }
    // Another one may still tell enough memory.
    if (capacity.length < ready.length) return { label: '', tone: 'unknown' }
    return { label: 'Too big for your machines', tone: 'none' }
  }

  const q = query.trim().toLowerCase()
  const matching = models.filter(
    (m) =>
      (!q || m.name.toLowerCase().includes(q) || m.org.toLowerCase().includes(q)) &&
      (!fitOnly || fitFor(m).tone !== 'none'),
  )
  const countFor = (t: Tab) => matching.filter((m) => t === 'all' || m.kind === t).length
  const rows = matching.filter((m) => tab === 'all' || m.kind === tab)

  return (
    <div className="flex flex-col gap-6">
      <div className="flex flex-wrap items-end justify-between gap-4 border-b border-border">
        <div role="tablist" aria-label="Model type" className="flex flex-wrap">
          {TABS.map((t) => {
            const on = tab === t.id
            return (
              <button
                key={t.id}
                type="button"
                role="tab"
                aria-selected={on}
                onClick={() => setTab(t.id)}
                className={`-mb-px flex min-h-11 items-center gap-2 border-b-2 px-3.5 text-[15px] ${
                  on
                    ? 'border-primary font-semibold text-foreground'
                    : 'border-transparent text-muted-foreground hover:text-foreground'
                }`}
              >
                {t.label}
                <span className="font-mono text-[13px] text-[#8794a8]">{countFor(t.id)}</span>
              </button>
            )
          })}
        </div>
        <label className="mb-2 flex min-h-11 flex-[0_1_360px] items-center gap-2.5 rounded border border-input bg-card px-3.5">
          <Search aria-hidden="true" className="size-[18px] text-muted-foreground" />
          <span className="sr-only">Search models</span>
          <input
            type="search"
            value={query}
            onChange={(e) => setQuery(e.target.value)}
            placeholder="Search models"
            className="min-w-0 flex-1 bg-transparent text-[15px] outline-none placeholder:text-[#8794a8]"
          />
        </label>
      </div>

      <div className="flex flex-wrap items-start gap-8">
        <aside aria-label="Filters" className="flex max-w-[260px] flex-[1_1_220px] flex-col gap-6">
          {machines.length > 0 ? (
            <label className="flex cursor-pointer items-start gap-3 rounded-md border border-primary bg-card p-3.5">
              <input
                type="checkbox"
                checked={fitOnly}
                onChange={(e) => setFitOnly(e.target.checked)}
                className="mt-0.5 size-[18px] accent-amber-500"
              />
              <span className="flex flex-col gap-1">
                <span className="font-medium">Fits my machines</span>
                <span className="text-[13px] leading-snug text-muted-foreground">
                  Hide models too big for every machine that’s online
                </span>
              </span>
            </label>
          ) : (
            <div className="flex flex-col gap-2 rounded-md border border-border bg-card p-3.5 text-sm">
              <span className="font-medium">See what fits</span>
              <span className="leading-snug text-muted-foreground">
                Connect a machine and every model shows whether it fits your GPU.
              </span>
              <Link href="/connect" className="text-amber-400 hover:text-amber-300">
                Connect a machine →
              </Link>
            </div>
          )}
          <div className="flex flex-col gap-2 text-sm text-muted-foreground">
            <span className="text-[13px] uppercase tracking-[0.06em] text-[#8794a8]">Browse by source</span>
            <Link href="/models/huggingface" className="py-1 hover:text-amber-400">
              All HuggingFace models →
            </Link>
            <Link href="/models/civitai" className="py-1 hover:text-amber-400">
              All CivitAI models →
            </Link>
          </div>
        </aside>

        <section aria-label="Results" className="flex min-w-0 flex-[999_1_560px] flex-col gap-3">
          <div className="flex justify-between text-sm text-muted-foreground">
            <span>
              {rows.length} {rows.length === 1 ? 'model' : 'models'}
            </span>
            <span>Hand-picked first, then most downloaded</span>
          </div>
          {rows.length === 0 && (
            <div className="rounded-md border border-dashed border-[#33425c] p-10 text-center text-muted-foreground">
              No models match. Try clearing the search or the fit filter.
            </div>
          )}
          {rows.map((m) => {
            const fit = fitFor(m)
            return (
              <Link
                key={m.id}
                href={modelHref(m.id)}
                className="flex flex-wrap items-center gap-5 rounded-md border border-border bg-card px-5 py-4 hover:border-[#496288]"
              >
                <div className="flex min-w-0 flex-[1_1_260px] flex-col gap-1.5">
                  <span className="font-mono text-xs text-[#8794a8]">{m.org}</span>
                  <span className="truncate text-[17px] font-semibold">{m.name}</span>
                </div>
                <div className="flex flex-wrap gap-1.5 text-xs">
                  <span className="rounded-sm bg-[#1b2433] px-2 py-0.5 text-[#cdd5e1]">{KIND_LABEL[m.kind]}</span>
                  {m.gated && <span className="rounded-sm bg-[#2d2410] px-2 py-0.5 text-amber-300">Gated</span>}
                </div>
                <div className="flex w-36 flex-col gap-1 text-sm">
                  {m.size && (
                    <>
                      <span>{formatBytes(m.size.bytes)}</span>
                      <span className="text-[13px] text-[#8794a8]">needs ≈{m.size.memoryGb} GB</span>
                    </>
                  )}
                </div>
                {fit.label && (
                  <span
                    className={`shrink-0 whitespace-nowrap rounded-sm px-2.5 py-1.5 text-[13px] ${TONE_CLASS[fit.tone]}`}
                  >
                    {fit.label}
                  </span>
                )}
              </Link>
            )
          })}
        </section>
      </div>
    </div>
  )
}

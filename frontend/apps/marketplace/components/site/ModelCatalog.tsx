'use client'

import { usableMemoryGb } from '@rbee/client'
import { Search } from 'lucide-react'
import Link from 'next/link'
import { useMemo, useState } from 'react'
import type { CatalogModel, ModelKind } from '@/lib/catalog'
import { useMachines } from '@/lib/useMachines'

type Tab = 'all' | ModelKind

const TABS: { id: Tab; label: string }[] = [
  { id: 'all', label: 'All' },
  { id: 'chat', label: 'Chat' },
  { id: 'code', label: 'Code' },
  { id: 'image', label: 'Image' },
]

type Fit = { label: string; tone: 'good' | 'some' | 'none' | 'unknown' }

const TONE_CLASS: Record<Fit['tone'], string> = {
  good: 'bg-[#0c2a22] text-emerald-300',
  some: 'bg-[#2d2410] text-amber-300',
  none: 'bg-[#2a1414] text-red-300',
  unknown: 'bg-[#1b2433] text-muted-foreground',
}

export function ModelCatalog({ models, initialType }: { models: CatalogModel[]; initialType: Tab }) {
  const [tab, setTab] = useState<Tab>(initialType)
  const [query, setQuery] = useState('')
  const [fitOnly, setFitOnly] = useState(false)
  const { machines, status } = useMachines()

  // Memory each online machine can give one model.
  const capacity = useMemo(
    () =>
      machines
        .filter((m) => status[m.id]?.online && !status[m.id]?.pairing)
        .map((m) => ({ name: m.name, gb: usableMemoryGb(status[m.id]?.devices ?? []).gb })),
    [machines, status],
  )

  const fitFor = (model: CatalogModel): Fit => {
    if (capacity.length === 0 || model.memoryGb === undefined) return { label: '', tone: 'unknown' }
    const fits = capacity.filter((c) => c.gb >= (model.memoryGb ?? Infinity))
    if (fits.length === capacity.length)
      return {
        label: capacity.length === 1 ? `Fits ${fits[0]?.name}` : `Fits all ${capacity.length} machines`,
        tone: 'good',
      }
    if (fits.length > 0) return { label: `Fits ${fits.map((f) => f.name).join(', ')}`, tone: 'some' }
    return { label: 'Too big for your machines', tone: 'none' }
  }

  const q = query.trim().toLowerCase()
  const matching = models.filter(
    (m) =>
      (!q || m.name.toLowerCase().includes(q) || m.org.toLowerCase().includes(q)) &&
      (!fitOnly || ['good', 'some'].includes(fitFor(m).tone)),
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
            <span>Most downloaded first</span>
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
                key={`${m.source}-${m.id}`}
                href={m.href}
                className="flex flex-wrap items-center gap-5 rounded-md border border-border bg-card px-5 py-4 hover:border-[#496288]"
              >
                <div className="flex min-w-0 flex-[1_1_260px] flex-col gap-1.5">
                  <span className="font-mono text-xs text-[#8794a8]">
                    {m.org} · {m.source}
                  </span>
                  <span className="truncate text-[17px] font-semibold">{m.name}</span>
                </div>
                <div className="flex flex-wrap gap-1.5 text-xs">
                  <span className="rounded-sm bg-[#1b2433] px-2 py-0.5 text-[#cdd5e1]">{m.kindLabel}</span>
                  <span className="rounded-sm bg-[#1b2433] px-2 py-0.5 text-[#cdd5e1]">{m.format}</span>
                  {!m.installable && (
                    <span className="rounded-sm bg-[#1b2433] px-2 py-0.5 text-[#8794a8]">Install coming soon</span>
                  )}
                </div>
                <div className="flex w-36 flex-col gap-1 text-sm">
                  <span>{m.downloadGb !== undefined ? `≈${m.downloadGb} GB` : 'Size unknown'}</span>
                  {m.memoryGb !== undefined && (
                    <span className="text-[13px] text-[#8794a8]">needs ≈{m.memoryGb} GB</span>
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

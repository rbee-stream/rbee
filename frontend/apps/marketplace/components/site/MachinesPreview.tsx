'use client'

// Hero panel on the home page: the visitor's own machines when they have connected some,
// otherwise a clearly labelled example.
import Link from 'next/link'
import { useMachines } from '@/lib/useMachines'

const EXAMPLE = [
  { name: 'gaming-pc', hw: 'RTX 4090 · 24 GB', state: 'Running Llama 3.1 8B' },
  { name: 'mac-studio', hw: 'M2 Ultra · 64 GB unified', state: 'Running SDXL' },
  { name: 'old-server', hw: '2× RTX 3090 · 48 GB', state: 'Idle' },
]

export function MachinesPreview() {
  const { machines, status, onlineCount } = useMachines()
  const live = machines.length > 0

  const rows = live
    ? machines.map((m) => {
        const s = status[m.id]
        const gpus = s?.devices.filter((d) => d.device_type === 'gpu') ?? []
        const hw =
          gpus.length > 0
            ? gpus.map((g) => `${g.name}${g.vram_gb ? ` · ${g.vram_gb} GB` : ''}`).join(', ')
            : s?.online
              ? 'CPU only'
              : m.url.replace(/^https?:\/\//, '')
        const state = s?.online === null || s === undefined ? 'Checking…' : s.online ? 'Online' : 'Offline'
        return { name: m.name, hw, state }
      })
    : EXAMPLE

  return (
    <div className="min-w-0 flex-[1_1_420px] overflow-hidden rounded-lg border border-border bg-card shadow-[0_28px_48px_rgba(0,0,0,0.5)]">
      <div className="flex items-center justify-between border-b border-border px-5 py-3.5">
        <span className="font-semibold">Your machines</span>
        <span className="flex items-center gap-2 text-sm text-muted-foreground">
          <span aria-hidden="true" className="size-2 rounded-full bg-emerald-500" />
          {live ? `${onlineCount} online` : '3 online'}
        </span>
      </div>
      <ul>
        {rows.map((row) => (
          <li
            key={row.name}
            className="flex items-center justify-between gap-4 border-b border-[#1c2638] px-5 py-4 last:border-b-0"
          >
            <div className="flex min-w-0 flex-col gap-1">
              <span className="font-mono text-sm">{row.name}</span>
              <span className="truncate text-sm text-[#8794a8]">{row.hw}</span>
            </div>
            <span
              className={`shrink-0 rounded-sm px-2.5 py-1 text-sm ${
                row.state.startsWith('Running') || row.state === 'Online'
                  ? 'bg-[#0c2a22] text-emerald-300'
                  : 'bg-[#1b2433] text-muted-foreground'
              }`}
            >
              {row.state}
            </span>
          </li>
        ))}
      </ul>
      <div className="bg-muted px-5 py-3.5 font-mono text-xs text-[#8794a8]">
        {live ? (
          <Link href="/machines" className="hover:text-amber-400">
            Manage machines →
          </Link>
        ) : (
          'Example. Connect a machine to see yours here.'
        )}
      </div>
    </div>
  )
}

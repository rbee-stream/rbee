'use client'

import { BeeMark } from '@rbee/ui/icons'
import Link from 'next/link'
import { usePathname } from 'next/navigation'
import { DOCS_URL, GITHUB_URL, INSTALL_DOCS_URL } from '@/lib/constants'
import { useMachines } from '@/lib/useMachines'

const LINKS = [
  { label: 'How it works', href: '/#how-it-works', external: true },
  { label: 'Docs', href: DOCS_URL, external: true },
  { label: 'Models', href: '/models' },
  { label: 'My machines', href: '/machines' },
  { label: 'GitHub', href: GITHUB_URL, external: true },
] as const

export function SiteNav() {
  const pathname = usePathname()
  const { machines, onlineCount } = useMachines()

  return (
    <header className="border-b border-border bg-background">
      <nav
        aria-label="Main"
        className="mx-auto flex max-w-7xl flex-wrap items-center justify-between gap-x-6 gap-y-2 px-4 py-3 sm:px-8"
      >
        <Link href="/" className="flex min-h-11 items-center gap-2.5 text-xl font-bold tracking-tight">
          <BeeMark size={28} aria-hidden="true" />
          rbee stream
        </Link>

        <div className="flex flex-wrap items-center text-[15px]">
          {LINKS.map((link) => {
            const active = !('external' in link) && pathname.startsWith(link.href)
            return (
              <Link
                key={link.label}
                href={link.href}
                aria-current={active ? 'page' : undefined}
                className={`px-3.5 py-3 transition-colors hover:text-amber-400 ${active ? 'text-amber-400' : ''}`}
              >
                {link.label}
              </Link>
            )
          })}
        </div>

        {machines.length > 0 ? (
          <Link
            href="/machines"
            className="flex min-h-11 items-center gap-2 rounded border border-border px-3.5 text-sm hover:border-[#496288]"
          >
            <span
              aria-hidden="true"
              className={`size-2 rounded-full ${onlineCount > 0 ? 'bg-emerald-500' : 'border border-muted-foreground'}`}
            />
            {onlineCount} of {machines.length} {machines.length === 1 ? 'machine' : 'machines'} online
          </Link>
        ) : (
          <a
            href={INSTALL_DOCS_URL}
            className="flex min-h-11 items-center rounded bg-primary px-4 text-[15px] font-semibold text-primary-foreground hover:bg-amber-400"
          >
            Get started
          </a>
        )}
      </nav>
    </header>
  )
}

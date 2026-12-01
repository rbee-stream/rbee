import Link from 'next/link'
import { ShippibilityBadge } from '@/components/site/ShippibilityBadge'
import { urls } from '@/lib/env'

const COLUMNS = [
  {
    title: 'rbee stream',
    links: [
      { label: 'How it works', href: '/#how-it-works' },
      { label: 'Installation', href: `${urls.docs}/getting-started/installation` },
      { label: 'Docs', href: urls.docs },
      { label: 'GitHub', href: urls.github.repo },
    ],
  },
  {
    title: 'On this site',
    links: [
      { label: 'Models', href: '/models' },
      { label: 'Workers', href: '/workers' },
      { label: 'My machines', href: '/machines' },
      { label: 'Connect a machine', href: '/connect' },
    ],
  },
  {
    title: 'Community',
    links: [
      { label: 'Discussions', href: urls.github.discussions },
      { label: 'Issues', href: urls.github.issues },
    ],
  },
]

export function SiteFooter() {
  return (
    <footer className="border-t border-border bg-[#0a111e]">
      <div className="mx-auto flex max-w-7xl flex-wrap justify-between gap-10 px-4 py-14 sm:px-8">
        <div className="flex max-w-72 flex-col gap-2.5">
          <span className="text-xl font-bold tracking-tight">rbee stream</span>
          <span className="text-sm leading-relaxed text-muted-foreground">
            One AI cloud from every GPU you own. Free and open source, GPL-3.0.
          </span>
          <ShippibilityBadge />
        </div>
        <div className="flex flex-wrap gap-16 text-sm">
          {COLUMNS.map((col) => (
            <div key={col.title} className="flex flex-col gap-2.5">
              <span className="text-muted-foreground">{col.title}</span>
              {col.links.map((link) => (
                <Link key={link.label} href={link.href} className="hover:text-amber-400">
                  {link.label}
                </Link>
              ))}
            </div>
          ))}
        </div>
      </div>
    </footer>
  )
}

'use client'

import { IconButton, Sheet, SheetContent, SheetTitle, SheetTrigger } from '@rbee/ui/atoms'
import { GitHubIcon } from '@rbee/ui/icons'
import { BrandLogo, ThemeToggle } from '@rbee/ui/molecules'
import { cn } from '@rbee/ui/utils'
import { Menu } from 'lucide-react'
import Link from 'next/link'
import { usePathname } from 'next/navigation'
import { useTheme } from 'next-themes'
import { useState } from 'react'
import pages from '@/app/_meta'
import { GITHUB_URL, SITE_URL } from '@/lib/site'

const SITE_LINKS = [
  { label: 'Home', href: SITE_URL },
  { label: 'Models', href: `${SITE_URL}/models` },
]
const BAR_LINKS = [...SITE_LINKS, { label: 'Docs', href: '/' }, { label: 'API', href: '/openai-api' }]
/** The same as in the sidebar of Nextra, which a phone does not show */
const PAGE_LINKS = Object.entries(pages).map(([name, label]) => ({ label, href: name === 'index' ? '/' : `/${name}` }))

const MENU_LINK = 'block rounded-md p-2 hover:bg-accent'

function Links({ links, className, onClick }: { links: typeof BAR_LINKS; className?: string; onClick?: () => void }) {
  const pathname = usePathname()
  return links.map(({ label, href }) => (
    <Link
      key={href}
      href={href}
      {...(onClick && { onClick })}
      aria-current={pathname === href ? 'page' : undefined}
      className={cn(
        'text-sm font-medium transition-colors hover:text-foreground',
        pathname === href ? 'text-foreground' : 'text-foreground/80',
        className,
      )}
    >
      {label}
    </Link>
  ))
}

export function Navigation() {
  const [menuOpen, setMenuOpen] = useState(false)
  const { setTheme } = useTheme()
  const closeMenu = () => setMenuOpen(false)
  return (
    <>
      <a
        href="#main"
        className="sr-only focus:not-sr-only focus:fixed focus:top-2 focus:left-2 focus:z-[60] rounded-md bg-primary px-3 py-2 text-primary-foreground shadow"
      >
        Skip to content
      </a>

      <nav
        aria-label="Primary"
        className="fixed top-0 inset-x-0 z-50 bg-background/95 supports-[backdrop-filter]:bg-background/70 backdrop-blur-sm border-b border-border/60"
      >
        <div className="px-4 sm:px-6 lg:px-8 mx-auto max-w-7xl grid grid-cols-[auto_1fr_auto] items-center h-16 md:h-14">
          <Link href={SITE_URL} aria-label="Go to homepage">
            <BrandLogo />
          </Link>

          <div className="hidden md:flex items-center justify-center gap-4 font-sans">
            <Links links={BAR_LINKS} />
          </div>

          <div className="flex items-center gap-3 justify-self-end col-start-3">
            <div className="flex items-center gap-1 rounded-md p-0.5 bg-muted/40 ring-1 ring-border/60">
              <IconButton asChild aria-label="Open rbee stream on GitHub" title="GitHub">
                <a href={GITHUB_URL} target="_blank" rel="noopener noreferrer">
                  <GitHubIcon size={20} />
                </a>
              </IconButton>
              <ThemeToggle setTheme={setTheme} />
            </div>
            <Sheet open={menuOpen} onOpenChange={setMenuOpen}>
              <SheetTrigger asChild>
                <IconButton aria-label="Open navigation menu" className="md:hidden hover:bg-accent">
                  <Menu className="size-5" />
                </IconButton>
              </SheetTrigger>
              <SheetContent side="right" className="w-[min(400px,100vw)] sm:w-[400px] p-0 overflow-y-auto">
                <div className="p-4 border-b border-border">
                  <SheetTitle className="text-lg leading-10 font-semibold">Menu</SheetTitle>
                </div>
                <div className="p-4">
                  <Links links={SITE_LINKS} className={MENU_LINK} onClick={closeMenu} />
                  <h2 className="mt-4 border-t border-border px-2 pt-4 pb-2 text-sm font-semibold">Documentation</h2>
                  <Links links={PAGE_LINKS} className={MENU_LINK} onClick={closeMenu} />
                </div>
              </SheetContent>
            </Sheet>
          </div>
        </div>
      </nav>
    </>
  )
}

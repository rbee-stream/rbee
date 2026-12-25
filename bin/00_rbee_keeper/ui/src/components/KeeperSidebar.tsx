import { ThemeToggle } from '@rbee/ui/molecules'
import { useQuery } from '@tanstack/react-query'
import { getVersion } from '@tauri-apps/api/app'
import { CrownIcon, HelpCircleIcon, HomeIcon, ServerIcon } from 'lucide-react'
import { Link, useLocation } from 'react-router-dom'
import { useMachines } from '@/services/services'
import { OpenLink } from './OpenLink'

export function KeeperSidebar() {
  const location = useLocation()
  const { data: machines = [] } = useMachines()
  const { data: version } = useQuery({ queryKey: ['version'], queryFn: getVersion, staleTime: Infinity })

  const mainNavigation = [
    {
      title: 'Services',
      href: '/',
      icon: HomeIcon,
      tooltip: 'Manage services',
    },
    {
      title: 'Queen',
      href: '/queen',
      icon: CrownIcon,
      tooltip: 'Queen web interface',
    },
  ]

  const secondaryNavigation = [
    {
      title: 'Help',
      href: '/help',
      icon: HelpCircleIcon,
      tooltip: 'Documentation',
    },
  ]

  return (
    <div className="h-full w-full flex flex-col border-r border-border bg-background">
      {/* Main navigation */}
      <div className="flex-1 overflow-y-auto">
        <div className="p-4 space-y-6">
          {/* Main section */}
          <div className="space-y-2">
            <h3 className="text-xs font-semibold font-serif text-muted-foreground uppercase tracking-wider px-2">
              Main
            </h3>
            <nav className="space-y-1">
              {mainNavigation.map((item) => {
                const isActive = location.pathname === item.href
                return (
                  <Link
                    key={item.href}
                    to={item.href}
                    title={item.tooltip}
                    className={`flex items-center gap-3 px-3 py-2 rounded-md text-sm font-medium transition-colors ${
                      isActive ? 'bg-primary text-primary-foreground' : 'text-foreground hover:bg-muted'
                    }`}
                  >
                    <item.icon className="w-4 h-4 flex-shrink-0" />
                    <span className="truncate">{item.title}</span>
                  </Link>
                )
              })}
            </nav>
          </div>

          {/* Marketplace: opens in the system browser */}
          <div className="space-y-2">
            <h3 className="text-xs font-semibold font-serif text-muted-foreground uppercase tracking-wider px-2">
              Marketplace
            </h3>
            <OpenLink url="https://rbee.stream" title="Browse models and workers on rbee.stream" />
          </div>

          {/* Hives section */}
          <div className="space-y-2">
            <h3 className="text-xs font-semibold font-serif text-muted-foreground uppercase tracking-wider px-2">
              Hives
            </h3>
            <nav className="space-y-1">
              {machines.map(({ name, url }) => {
                const href = `/hive/${encodeURIComponent(name)}`
                const isActive = location.pathname === href
                return (
                  <Link
                    key={name}
                    to={href}
                    title={url ?? undefined}
                    className={`flex items-center gap-3 px-3 py-2 rounded-md text-sm font-medium transition-colors ${
                      isActive ? 'bg-primary text-primary-foreground' : 'text-foreground hover:bg-muted'
                    }`}
                  >
                    <ServerIcon className="w-4 h-4 flex-shrink-0" />
                    <span className="truncate">{name}</span>
                  </Link>
                )
              })}
            </nav>
          </div>
        </div>
      </div>

      {/* System section */}
      <div className="border-t border-border p-4">
        <div className="space-y-2">
          <h3 className="text-xs font-semibold font-serif text-muted-foreground uppercase tracking-wider px-2">
            System
          </h3>
          <nav className="space-y-1">
            {secondaryNavigation.map((item) => {
              const isActive = location.pathname === item.href
              return (
                <Link
                  key={item.href}
                  to={item.href}
                  title={item.tooltip}
                  className={`flex items-center gap-3 px-3 py-2 rounded-md text-sm font-medium transition-colors ${
                    isActive ? 'bg-primary text-primary-foreground' : 'text-foreground hover:bg-muted'
                  }`}
                >
                  <item.icon className="w-4 h-4 flex-shrink-0" />
                  <span className="truncate">{item.title}</span>
                </Link>
              )
            })}
          </nav>
        </div>
      </div>

      {/* Footer */}
      <div className="border-t border-border p-4">
        <div className="flex items-center justify-between">
          <span className="text-xs text-muted-foreground font-mono">{version && `v${version}`}</span>
          <ThemeToggle />
        </div>
      </div>
    </div>
  )
}

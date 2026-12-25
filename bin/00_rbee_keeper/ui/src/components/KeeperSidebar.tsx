import { ThemeToggle } from '@rbee/ui/molecules'
import { useQuery } from '@tanstack/react-query'
import { getVersion } from '@tauri-apps/api/app'
import { CrownIcon, HelpCircleIcon, HomeIcon, type LucideIcon, ServerIcon } from 'lucide-react'
import type { ReactNode } from 'react'
import { Link, useLocation } from 'react-router-dom'
import { useMachines } from '@/services/services'
import { ENTRY, OpenLink } from './OpenLink'

function NavSection({ title, children }: { title: string; children: ReactNode }) {
  return (
    <div className="space-y-2">
      <h3 className="text-xs font-semibold font-serif text-muted-foreground uppercase tracking-wider px-2">{title}</h3>
      <nav className="space-y-1">{children}</nav>
    </div>
  )
}

interface NavItemProps {
  to: string
  icon: LucideIcon
  name: string
  tooltip?: string | undefined
}

function NavItem({ to, icon: Icon, name, tooltip }: NavItemProps) {
  const isActive = useLocation().pathname === to
  return (
    <Link
      to={to}
      title={tooltip}
      className={`${ENTRY} ${isActive ? 'bg-primary text-primary-foreground' : 'text-foreground hover:bg-muted'}`}
    >
      <Icon className="w-4 h-4 flex-shrink-0" />
      <span className="truncate">{name}</span>
    </Link>
  )
}

export function KeeperSidebar() {
  const { data: machines = [] } = useMachines()
  const { data: version } = useQuery({ queryKey: ['version'], queryFn: getVersion, staleTime: Infinity })

  return (
    <div className="h-full w-full flex flex-col border-r border-border bg-background">
      <div className="flex-1 overflow-y-auto p-4 space-y-6">
        <NavSection title="Main">
          <NavItem to="/" icon={HomeIcon} name="Services" tooltip="Manage services" />
          <NavItem to="/queen" icon={CrownIcon} name="Queen" tooltip="Queen web interface" />
        </NavSection>
        <NavSection title="Marketplace">
          <OpenLink url="https://rbee.stream" title="Browse models and workers on rbee.stream" />
        </NavSection>
        <NavSection title="Hives">
          {machines.map(({ name, url }) => (
            <NavItem
              key={name}
              to={`/hive/${encodeURIComponent(name)}`}
              icon={ServerIcon}
              name={name}
              tooltip={url ?? undefined}
            />
          ))}
        </NavSection>
      </div>

      <div className="border-t border-border p-4">
        <NavSection title="System">
          <NavItem to="/help" icon={HelpCircleIcon} name="Help" tooltip="Documentation" />
        </NavSection>
      </div>

      <div className="border-t border-border p-4">
        <div className="flex items-center justify-between">
          <span className="text-xs text-muted-foreground font-mono">{version && `v${version}`}</span>
          <ThemeToggle />
        </div>
      </div>
    </div>
  )
}

// Starts or stops the queen or a hive, with the rarer commands in its menu

import { Button, DropdownMenuItem, SplitButton } from '@rbee/ui/atoms'
import { Download, Play, Square, Trash2 } from 'lucide-react'

interface ServiceActionButtonProps {
  isInstalled: boolean
  isRunning: boolean
  isExecuting: boolean
  actions: {
    start: () => void
    stop: () => void
    install?: () => void
    uninstall?: () => void
  }
}

export function ServiceActionButton({ isInstalled, isRunning, isExecuting, actions }: ServiceActionButtonProps) {
  const { start, stop, install, uninstall } = actions

  const mainAction = !isInstalled
    ? {
        action: install,
        icon: <Download className="h-4 w-4" />,
        label: 'Install and start',
        variant: 'default' as const,
      }
    : isRunning
      ? { action: stop, icon: <Square className="h-4 w-4" />, label: 'Stop', variant: 'destructive' as const }
      : { action: start, icon: <Play className="h-4 w-4" />, label: 'Start', variant: 'default' as const }

  const button = {
    variant: mainAction.variant,
    onClick: () => mainAction.action?.(),
    disabled: isExecuting || !mainAction.action,
    className: 'w-full',
  }

  if (!isInstalled || !uninstall) {
    return (
      <Button {...button}>
        {mainAction.icon}
        {mainAction.label}
      </Button>
    )
  }
  return (
    <SplitButton
      {...button}
      icon={mainAction.icon}
      dropdownContent={
        <DropdownMenuItem onClick={uninstall} variant="destructive">
          <Trash2 className="mr-2 h-4 w-4" />
          Uninstall
        </DropdownMenuItem>
      }
    >
      {mainAction.label}
    </SplitButton>
  )
}

/** For what the app can not install itself */
export function InstallHint() {
  return (
    <p className="text-xs text-muted-foreground">
      Not installed. Install it with: <code className="font-mono">curl -fsSL https://rbee.stream/install | sh</code>
    </p>
  )
}

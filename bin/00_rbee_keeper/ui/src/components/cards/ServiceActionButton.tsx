// Starts or stops the queen or a hive, with the rarer commands in its menu

import { Button, DropdownMenuItem, SplitButton } from '@rbee/ui/atoms'
import { Play, RotateCw, Square, Trash2 } from 'lucide-react'
import type { ServiceState } from '@/generated/bindings'
import type { Service } from '@/services/services'

interface ServiceActionButtonProps {
  service: Service
  /** `undefined` when it is not known */
  state: ServiceState | undefined
  busy: boolean
  run: (command: Service['start']) => void
}

export function ServiceActionButton({ service, state, busy, run }: ServiceActionButtonProps) {
  const { start, stop, restart, uninstall } = service
  const main =
    state === 'running' || state === 'starting'
      ? { command: stop, icon: <Square className="h-4 w-4" />, label: 'Stop', variant: 'destructive' as const }
      : { command: start, icon: <Play className="h-4 w-4" />, label: 'Start', variant: 'default' as const }
  const button = {
    variant: main.variant,
    onClick: () => run(main.command),
    disabled: busy,
    className: 'w-full',
  }

  if (!restart && !uninstall) {
    return (
      <Button {...button}>
        {main.icon}
        {main.label}
      </Button>
    )
  }
  return (
    <SplitButton
      {...button}
      icon={main.icon}
      dropdownContent={
        <>
          {restart && (
            <DropdownMenuItem onClick={() => run(restart)}>
              <RotateCw className="mr-2 h-4 w-4" />
              Restart
            </DropdownMenuItem>
          )}
          {uninstall && (
            <DropdownMenuItem onClick={() => run(uninstall)} variant="destructive">
              <Trash2 className="mr-2 h-4 w-4" />
              Uninstall
            </DropdownMenuItem>
          )}
        </>
      }
    >
      {main.label}
    </SplitButton>
  )
}

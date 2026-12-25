import { Card, CardAction, CardContent, CardDescription, CardHeader, CardTitle } from '@rbee/ui/atoms'
import type { DaemonStatus } from '@/generated/bindings'
import { QueryContainer } from '../../containers/QueryContainer'
import { useCommandStore } from '../../store/commandStore'
import { useQueen, useQueenActions } from '../../store/queenQueries'
import { StatusBadge } from '../StatusBadge'
import { InstallHint, ServiceActionButton } from './ServiceActionButton'

export function QueenCard() {
  const { data: queen, isLoading, error, refetch } = useQueen()
  const actions = useQueenActions()
  const { isExecuting } = useCommandStore()

  return (
    <QueryContainer<DaemonStatus>
      isLoading={isLoading}
      error={error?.message ?? null}
      data={queen ?? null}
      onRetry={() => refetch()}
      metadata={{ name: 'Queen', description: 'Smart API server' }}
    >
      {({ is_installed, is_running }) => (
        <Card className="w-80 h-80 max-w-sm flex flex-col">
          <CardHeader>
            <CardTitle>Queen</CardTitle>
            <CardDescription>Smart API server</CardDescription>
            <CardAction>
              <StatusBadge
                status={!is_installed ? 'unknown' : is_running ? 'running' : 'stopped'}
                onClick={() => refetch()}
              />
            </CardAction>
          </CardHeader>
          <div className="flex-1" />
          <CardContent>
            <div className="space-y-4">
              <p className="text-sm text-muted-foreground leading-relaxed">
                Job router that dispatches inference requests to workers in the correct hive
              </p>
              {!is_installed && <InstallHint />}
              <ServiceActionButton
                isInstalled={is_installed}
                isRunning={is_running}
                isExecuting={isExecuting}
                actions={actions}
              />
            </div>
          </CardContent>
        </Card>
      )}
    </QueryContainer>
  )
}

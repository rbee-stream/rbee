import { Card, CardAction, CardContent, CardDescription, CardHeader, CardTitle } from '@rbee/ui/atoms'
import type { DaemonStatus } from '@/generated/bindings'
import { QueryContainer } from '../../containers/QueryContainer'
import { useCommandStore } from '../../store/commandStore'
import { LOCALHOST, useHive, useHiveActions } from '../../store/hiveQueries'
import { StatusBadge } from '../StatusBadge'
import { InstallHint, ServiceActionButton } from './ServiceActionButton'

interface HiveCardProps {
  hiveId: string
  title: string
  description: string
}

export function HiveCard({ hiveId, title, description }: HiveCardProps) {
  const { data: hive, isLoading, error, refetch } = useHive(hiveId)
  const { start, stop, uninstall, installAndStart } = useHiveActions()
  const { isExecuting } = useCommandStore()
  const isLocal = hiveId === LOCALHOST

  return (
    <QueryContainer<DaemonStatus>
      isLoading={isLoading}
      error={error?.message ?? null}
      data={hive ?? null}
      onRetry={() => refetch()}
      metadata={{ name: `${title} Hive`, description }}
    >
      {({ is_installed, is_running }) => (
        <Card className="w-80 h-80 max-w-sm flex flex-col">
          <CardHeader>
            <CardTitle>{title} Hive</CardTitle>
            <CardDescription>{description}</CardDescription>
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
              {!is_installed && isLocal && <InstallHint />}
              <ServiceActionButton
                isInstalled={is_installed}
                isRunning={is_running}
                isExecuting={isExecuting}
                actions={{
                  start: () => start(hiveId),
                  stop: () => stop(hiveId),
                  uninstall: () => uninstall(hiveId),
                  ...(isLocal ? {} : { install: () => installAndStart(hiveId) }),
                }}
              />
            </div>
          </CardContent>
        </Card>
      )}
    </QueryContainer>
  )
}

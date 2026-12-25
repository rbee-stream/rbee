import { Card, CardAction, CardContent, CardDescription, CardHeader, CardTitle } from '@rbee/ui/atoms'
import { type Service, useAction, useStatus } from '@/services/services'
import { ErrorAlert } from '../ErrorAlert'
import { StatusBadge } from '../StatusBadge'
import { ServiceActionButton } from './ServiceActionButton'

export function ServiceCard({ service, description }: { service: Service; description: string }) {
  const { data: state, error: unknown, isFetching, refetch } = useStatus(service)
  const { run, busy, error } = useAction(service)
  const shown = error ?? unknown

  return (
    <Card role="region" aria-label={service.title} className="w-80 min-h-80 max-w-sm flex flex-col">
      <CardHeader>
        <CardTitle>{service.title}</CardTitle>
        <CardDescription>{description}</CardDescription>
        <CardAction>
          <StatusBadge
            status={(!unknown && state) || 'unknown'}
            onClick={() => refetch()}
            // On this machine it is asked for all the time, which would make the badge flicker.
            isLoading={busy || (isFetching && !service.local)}
          />
        </CardAction>
      </CardHeader>
      <div className="flex-1" />
      <CardContent>
        <div className="space-y-4">
          {shown && <ErrorAlert error={shown} />}
          <ServiceActionButton service={service} state={unknown ? undefined : state} busy={busy} run={run} />
        </div>
      </CardContent>
    </Card>
  )
}

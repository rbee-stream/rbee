// A card for each machine on the list. Each asks for its own status, so a slow machine holds up no other.

import { Card, CardHeader } from '@rbee/ui/atoms'
import { Loader2 } from 'lucide-react'
import { LOCALHOST, useMachines } from '../store/hiveQueries'
import { HiveCard } from './cards/HiveCard'

export function InstalledHiveList() {
  const { data: machines = [], isLoading, error } = useMachines()

  if (isLoading || error) {
    return (
      <Card className="w-80 h-80 max-w-sm flex flex-col">
        <CardHeader>
          <div className="flex items-center gap-2">
            {isLoading && <Loader2 className="h-4 w-4 animate-spin" />}
            <span className="text-sm text-muted-foreground">{error?.message ?? 'Loading machines...'}</span>
          </div>
        </CardHeader>
      </Card>
    )
  }

  return (
    <>
      {machines.map(({ name, url }) => (
        <HiveCard
          key={name}
          hiveId={name}
          title={name}
          description={url ?? (name === LOCALHOST ? 'This machine' : 'No address')}
        />
      ))}
    </>
  )
}

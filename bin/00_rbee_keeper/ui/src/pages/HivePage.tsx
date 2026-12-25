// The web page of the hive of one machine, when that runs

import { getIframeUrl } from '@rbee/shared-config'
import { Alert, AlertDescription, AlertTitle, Button } from '@rbee/ui/atoms'
import { AlertCircle, Loader2, PlayCircle } from 'lucide-react'
import { useParams } from 'react-router-dom'
import { ServiceFrame } from '../components/ServiceFrame'
import { LOCALHOST, useHive, useHiveActions, useMachines } from '../store/hiveQueries'

function HiveIframeContent({ hiveId }: { hiveId: string }) {
  const { data: hive, isLoading, error } = useHive(hiveId)
  const { data: machines, isLoading: listLoading } = useMachines()
  const { start } = useHiveActions()

  // Loading state
  if ((isLoading && !hive) || listLoading) {
    return (
      <div className="flex items-center justify-center h-full">
        <Loader2 className="h-6 w-6 animate-spin text-muted-foreground" />
      </div>
    )
  }

  // Error state
  if (error && !hive) {
    return (
      <div className="flex items-center justify-center h-full">
        <Alert variant="destructive" className="max-w-md">
          <AlertCircle className="h-4 w-4" />
          <AlertTitle>Failed to load hive</AlertTitle>
          <AlertDescription>
            <p>{error.message}</p>
          </AlertDescription>
        </Alert>
      </div>
    )
  }

  const machine = machines?.find(({ name }) => name === hiveId)
  if (!hive || !machine) {
    return (
      <div className="flex items-center justify-center h-full">
        <Alert variant="destructive" className="max-w-md">
          <AlertCircle className="h-4 w-4" />
          <AlertTitle>Hive not found</AlertTitle>
          <AlertDescription className="space-y-4">
            <p>The hive "{hiveId}" could not be found.</p>
            <Button variant="outline" size="sm" asChild>
              <a href="/">Go to Services</a>
            </Button>
          </AlertDescription>
        </Alert>
      </div>
    )
  }

  if (!hive.is_installed) {
    return (
      <div className="flex items-center justify-center h-full">
        <Alert variant="destructive" className="max-w-md">
          <AlertCircle className="h-4 w-4" />
          <AlertTitle>Hive not installed</AlertTitle>
          <AlertDescription className="space-y-4">
            <p>The hive "{hiveId}" is not installed yet.</p>
            <Button variant="outline" size="sm" asChild>
              <a href="/">Go to Services</a>
            </Button>
          </AlertDescription>
        </Alert>
      </div>
    )
  }

  if (!hive.is_running) {
    return (
      <div className="flex items-center justify-center h-full">
        <Alert variant="destructive" className="max-w-md">
          <AlertCircle className="h-4 w-4" />
          <AlertTitle>Hive is not running</AlertTitle>
          <AlertDescription className="space-y-4">
            <p>Start the hive to access the web interface.</p>
            <div className="flex gap-2">
              <Button onClick={() => start(hiveId)} size="sm">
                <PlayCircle className="h-4 w-4 mr-2" />
                Start Hive
              </Button>
              <Button variant="outline" size="sm" asChild>
                <a href="/">Go to Services</a>
              </Button>
            </div>
          </AlertDescription>
        </Alert>
      </div>
    )
  }

  // In development the page of the local hive comes from its own Vite server.
  const url = hiveId === LOCALHOST && import.meta.env.DEV ? getIframeUrl('hive', true) : machine.url
  return url ? <ServiceFrame src={url} title={`${hiveId} Web Interface`} /> : null
}

export default function HivePage() {
  const { hiveId } = useParams<{ hiveId: string }>()

  if (!hiveId) {
    return (
      <div className="flex items-center justify-center h-full">
        <Alert variant="destructive" className="max-w-md">
          <AlertCircle className="h-4 w-4" />
          <AlertTitle>Invalid URL</AlertTitle>
          <AlertDescription>
            <p>No hive ID specified in the URL.</p>
          </AlertDescription>
        </Alert>
      </div>
    )
  }

  // TEAM-374: No PageContainer - causes double title and padding issues
  // Iframe needs full height without extra padding (matching QueenPage pattern)
  return <HiveIframeContent hiveId={hiveId} />
}

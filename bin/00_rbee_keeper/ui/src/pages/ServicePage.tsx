// The web page of the queen or of the hive of one machine, when that runs

import { Button } from '@rbee/ui/atoms'
import { useMutation } from '@tanstack/react-query'
import { Loader2, PlayCircle } from 'lucide-react'
import { Link, useParams } from 'react-router-dom'
import { commands, type Page } from '@/generated/bindings'
import { hive, queen, type Service, unwrap, useAction, usePage, useStatus } from '@/services/services'
import { ErrorAlert } from '../components/ErrorAlert'
import { ServiceFrame } from '../components/ServiceFrame'

const addressOf = ({ url, token }: Page) => (token ? `${url}/#token=${encodeURIComponent(token)}` : url)

function ServiceView({ service }: { service: Service }) {
  const status = useStatus(service)
  const page = usePage(service)
  const { run, busy, error } = useAction(service)

  // The state of another machine takes a while, or can not be asked for. Its page can work all the same. On this
  // machine the page alone tells whether the service runs, because its address is known only then.
  if (page.isSuccess && (service.local || status.data !== 'stopped')) {
    const src = addressOf(page.data)
    // By its key, because a new token alone does not load the page again.
    return <ServiceFrame key={src} src={src} title={`${service.title} web interface`} />
  }

  if (page.isPending || status.isPending || status.data === 'starting' || busy) {
    return (
      <div className="flex items-center justify-center h-full">
        <Loader2 className="h-6 w-6 animate-spin text-muted-foreground" aria-label="Loading" />
      </div>
    )
  }

  // The page of a service that runs can still fail, as when the list of machines can not be read.
  const running = status.isSuccess && status.data === 'running'
  const reason = running ? page.error : (status.error ?? error)
  return (
    <div className="flex items-center justify-center h-full">
      <div className="max-w-md space-y-4 p-4">
        {!running && <p>{service.title} does not run.</p>}
        {reason && <ErrorAlert error={reason} />}
        <div className="flex gap-2">
          {!running && (
            <Button onClick={() => run(service.start)} size="sm">
              <PlayCircle className="h-4 w-4 mr-2" />
              Start
            </Button>
          )}
          <Button variant="outline" size="sm" asChild>
            <Link to="/">Go to Services</Link>
          </Button>
        </div>
      </div>
    </div>
  )
}

/** The code with which a browser can use this machine. The hive gives it when it is asked for. */
function PairingCode({ name }: { name: string }) {
  const code = useMutation({ mutationFn: () => unwrap(commands.hivePairingCode(name)) })
  return (
    <div className="flex flex-wrap items-center gap-3 border-b border-border px-4 py-2 text-sm">
      <Button variant="outline" size="sm" onClick={() => code.mutate()} disabled={code.isPending}>
        Show pairing code
      </Button>
      {code.data && (
        <span>
          Enter <code className="font-mono font-semibold">{code.data}</code> on rbee.stream to control {name} from there
        </span>
      )}
      {code.error && <ErrorAlert error={code.error} />}
    </div>
  )
}

export function QueenPage() {
  return <ServiceView service={queen} />
}

export function MachinePage() {
  const { name = '' } = useParams()
  return (
    // By its key, so that nothing of another machine stays.
    <div key={name} className="flex h-full flex-col">
      <PairingCode name={name} />
      <div className="min-h-0 flex-1">
        <ServiceView service={hive(name)} />
      </div>
    </div>
  )
}

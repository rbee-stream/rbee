import { stopWorker, type WorkerInfo, workerStatus } from '@rbee/client'
import { Button } from '@rbee/ui/atoms'
import { HIVE_URL, useChange, useInstalledWorkers, useWorkers } from '../useHive'
import { Row, Section } from './Section'

export function Workers() {
  return (
    <Section
      title="Workers"
      description="Programs that serve a model"
      list={useWorkers()}
      empty="No worker is running. Start one from a model."
      row={(worker) => <RunningWorker key={worker.id} worker={worker} />}
    />
  )
}

function RunningWorker({ worker }: { worker: WorkerInfo }) {
  const stop = useChange(() => stopWorker(HIVE_URL, worker.id))
  const [action, busy] = worker.state === 'failed' ? ['Remove', 'Removing…'] : ['Stop', 'Stopping…']
  const stopping = stop.pending || worker.state === 'stopping'
  return (
    <Row
      title={worker.model}
      detail={`${worker.id} · ${workerStatus(worker)}`}
      error={stop.error ?? (worker.reason ? new Error(worker.reason) : null)}
    >
      <Button
        size="sm"
        variant="outline"
        disabled={stopping}
        onClick={() => stop.run()}
        aria-label={`${action} ${worker.id}`}
      >
        {stopping ? busy : action}
      </Button>
    </Row>
  )
}

export function InstalledWorkers() {
  return (
    <Section
      title="Installed workers"
      description="Worker programs on this machine"
      list={useInstalledWorkers()}
      empty="None yet. The hive installs one when you start the first worker."
      row={(worker) => (
        <Row
          key={worker.path}
          title={`Worker for ${worker.backend}`}
          detail={`${worker.version} · ${(worker.size / 1_000_000).toFixed(1)} MB`}
        />
      )}
    />
  )
}

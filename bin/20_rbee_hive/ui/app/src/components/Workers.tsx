import { type WorkerProcess, stopWorker } from '@rbee/client'
import { Button } from '@rbee/ui/atoms'
import { HIVE_URL, useChange, useInstalledWorkers, useWorkers } from '../useHive'
import { Row, Section } from './Section'

export function Workers() {
  return (
    <Section
      title="Workers"
      description="Processes that serve a model"
      list={useWorkers()}
      empty="No worker is running. Start one from a model."
      row={(worker) => <RunningWorker key={worker.pid} worker={worker} />}
    />
  )
}

function RunningWorker({ worker }: { worker: WorkerProcess }) {
  const stop = useChange(() => stopWorker(HIVE_URL, worker.pid))
  return (
    <Row title={worker.model || worker.id} detail={`${worker.id} · process ${worker.pid}`} error={stop.error}>
      <Button
        size="sm"
        variant="outline"
        disabled={stop.pending}
        onClick={() => stop.run()}
        aria-label={`Stop ${worker.id}`}
      >
        {stop.pending ? 'Stopping…' : 'Stop'}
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
          key={worker.id}
          title={worker.name}
          detail={`${worker.version} · ${(worker.size / 1_000_000).toFixed(1)} MB`}
        />
      )}
    />
  )
}

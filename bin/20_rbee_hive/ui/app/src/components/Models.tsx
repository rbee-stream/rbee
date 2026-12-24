import { cancelJob, deleteModel, downloadModel, type HiveDevice, type HiveModel, spawnWorker } from '@rbee/client'
import { Button, Input, Label } from '@rbee/ui/atoms'
import { useRef, useState } from 'react'
import { HIVE_URL, succeed, useChange, useDevices, useModels } from '../useHive'
import { ErrorText, Row, Section } from './Section'

const formatGb = (bytes: number) => `${(bytes / 1_000_000_000).toFixed(2)} GB`

export function Models() {
  const models = useModels()
  const devices = useDevices()
  return (
    <Section
      title="Models"
      description="Models on this machine. Find more on rbee.stream."
      list={models}
      empty="No models yet. Download one to start a worker."
      row={(model) =>
        model.state === 'downloading' ? (
          <DownloadingModel key={model.id} model={model} />
        ) : (
          <ReadyModel key={model.id} model={model} devices={devices.data} />
        )
      }
    >
      <DownloadForm />
    </Section>
  )
}

function DownloadForm() {
  const [name, setName] = useState('')
  const cancel = useRef<AbortController | null>(null)
  const download = useChange((model: string, onProgress) => {
    cancel.current = new AbortController()
    return succeed(downloadModel(HIVE_URL, model, onProgress, cancel.current.signal))
  })

  return (
    <form
      className="space-y-2"
      onSubmit={(event) => {
        event.preventDefault()
        download.run(name.trim())
      }}
    >
      <Label htmlFor="download">Download from Hugging Face</Label>
      <div className="flex gap-2">
        <Input
          id="download"
          value={name}
          onChange={(event) => setName(event.target.value)}
          placeholder="org/repo or org/repo:file.gguf"
          disabled={download.pending}
        />
        <Button type="submit" disabled={download.pending || !name.trim()}>
          {download.pending ? 'Downloading…' : 'Download'}
        </Button>
        {download.pending && (
          <Button type="button" variant="outline" onClick={() => cancel.current?.abort()}>
            Cancel
          </Button>
        )}
      </div>
      {download.progress && <p className="truncate text-xs text-muted-foreground">{download.progress}</p>}
      <ErrorText error={download.error} />
    </form>
  )
}

function DownloadingModel({ model }: { model: HiveModel }) {
  const cancel = useChange((jobId: string) => cancelJob(HIVE_URL, jobId))
  const { job_id, percent } = model
  return (
    <Row
      title={model.id}
      detail={percent === undefined ? 'Downloading…' : `Downloading ${Math.round(percent)}%`}
      error={cancel.error}
    >
      {job_id && (
        <Button size="sm" variant="outline" disabled={cancel.pending} onClick={() => cancel.run(job_id)}>
          Cancel
        </Button>
      )}
    </Row>
  )
}

function ReadyModel({ model, devices }: { model: HiveModel; devices: HiveDevice[] | undefined }) {
  const start = useChange((on: HiveDevice[], onProgress) => succeed(spawnWorker(HIVE_URL, model.id, on, onProgress)))
  const remove = useChange(() => deleteModel(HIVE_URL, model.id))
  const busy = start.pending || remove.pending
  return (
    <Row title={model.id} detail={formatGb(model.size)} progress={start.progress} error={start.error ?? remove.error}>
      <Button
        size="sm"
        // The hive's devices decide which kind of worker to ask for.
        disabled={busy || !devices}
        onClick={() => {
          if (!devices) return
          remove.clear()
          start.run(devices)
        }}
        aria-label={`Start a worker with ${model.id}`}
      >
        {start.pending ? 'Starting…' : 'Start'}
      </Button>
      <Button
        size="sm"
        variant="outline"
        disabled={busy}
        onClick={() => {
          start.clear()
          remove.run()
        }}
        aria-label={`Delete ${model.id}`}
      >
        {remove.pending ? 'Deleting…' : 'Delete'}
      </Button>
    </Row>
  )
}

import { cancelJob, deleteModel, followJob, type HiveModel, spawnWorker, startDownload } from '@rbee/client'
import { Button, Input, Label } from '@rbee/ui/atoms'
import { useState } from 'react'
import { HIVE_URL, succeed, useChange, useModels } from '../useHive'
import { ErrorText, Row, Section } from './Section'

const formatGb = (bytes: number) => `${(bytes / 1_000_000_000).toFixed(2)} GB`

export function Models() {
  const models = useModels()
  return (
    <Section
      title="Models"
      description="Models on this machine. Find more on rbee.stream."
      list={models}
      empty="No models yet. Download one to start a worker."
      row={(model) =>
        model.state === 'ready' ? (
          <ReadyModel key={model.id} model={model} />
        ) : (
          <UnfinishedModel key={model.id} model={model} />
        )
      }
    >
      <DownloadForm />
    </Section>
  )
}

function DownloadForm() {
  const [name, setName] = useState('')
  /** Of the download that this form follows, once the hive accepted it */
  const [job, setJob] = useState<string | null>(null)
  const download = useChange(async (model: string, onProgress) => {
    const jobId = await startDownload(HIVE_URL, model)
    setJob(jobId)
    try {
      await succeed(followJob(HIVE_URL, jobId, onProgress))
    } finally {
      setJob(null)
    }
  })
  const cancel = useChange((jobId: string) => cancelJob(HIVE_URL, jobId))

  return (
    <form
      className="space-y-2"
      onSubmit={(event) => {
        event.preventDefault()
        cancel.clear()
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
        {job && (
          <Button type="button" variant="outline" disabled={cancel.pending} onClick={() => cancel.run(job)}>
            Cancel
          </Button>
        )}
      </div>
      {download.progress && <p className="truncate text-xs text-muted-foreground">{download.progress}</p>}
      <ErrorText error={download.error ?? cancel.error} />
    </form>
  )
}

/** A download, or the part that is left of one. One component for both, so that why a download failed stays here. */
function UnfinishedModel({ model }: { model: HiveModel }) {
  const cancel = useChange((jobId: string) => cancelJob(HIVE_URL, jobId))
  const goOn = useChange(async () => {
    await succeed(followJob(HIVE_URL, await startDownload(HIVE_URL, model.id)))
  })
  const remove = useChange(() => deleteModel(HIVE_URL, model.id))
  const { job_id, percent } = model
  const share = percent == null ? '' : ` ${Math.round(percent)}%`
  if (model.state === 'downloading') {
    return (
      <Row title={model.id} detail={share ? `Downloading${share}` : 'Downloading…'} error={cancel.error}>
        {job_id && (
          <Button size="sm" variant="outline" disabled={cancel.pending} onClick={() => cancel.run(job_id)}>
            Cancel
          </Button>
        )}
      </Row>
    )
  }
  const busy = goOn.pending || remove.pending
  return (
    <Row
      title={model.id}
      detail={`Stopped at${share || ' 0%'} of ${formatGb(model.size)}`}
      error={goOn.error ?? remove.error}
    >
      <Button
        size="sm"
        disabled={busy}
        onClick={() => {
          cancel.clear()
          remove.clear()
          goOn.run()
        }}
        aria-label={`Go on with the download of ${model.id}`}
      >
        Go on
      </Button>
      <Button
        size="sm"
        variant="outline"
        disabled={busy}
        onClick={() => {
          goOn.clear()
          remove.run()
        }}
        aria-label={`Delete ${model.id}`}
      >
        {remove.pending ? 'Deleting…' : 'Delete'}
      </Button>
    </Row>
  )
}

function ReadyModel({ model }: { model: HiveModel }) {
  const start = useChange<void>(async (_, onProgress) => {
    await succeed(followJob(HIVE_URL, await spawnWorker(HIVE_URL, model.id), onProgress))
  })
  const remove = useChange(() => deleteModel(HIVE_URL, model.id))
  const busy = start.pending || remove.pending
  const users = model.used_by.length > 0 ? ` · used by ${model.used_by.join(', ')}` : ''
  return (
    <Row
      title={model.id}
      detail={formatGb(model.size) + users}
      progress={start.progress}
      error={start.error ?? remove.error}
    >
      <Button
        size="sm"
        disabled={busy}
        onClick={() => {
          remove.clear()
          start.run()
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

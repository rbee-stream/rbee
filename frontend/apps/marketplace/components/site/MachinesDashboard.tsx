'use client'

import { cancelJob, type HiveModel, quantOf } from '@rbee/client'
import Link from 'next/link'
import { useState } from 'react'
import { download } from '@/lib/download'
import { formatBytes } from '@/lib/format'
import { startWorker } from '@/lib/startWorker'
import { useFollowing } from '@/lib/useFollowing'
import {
  type Failure,
  isOvertaken,
  type KnownMachine,
  type MachineState,
  type ModelOnMachine,
  modelOn,
  reconnect,
  removeMachine,
  useMachines,
} from '@/lib/useMachines'
import { workerWarning } from '@/lib/workers'
import { PairForm, RefusedWebsite } from './PairForm'

const STATE_LABEL: Record<MachineState['kind'], string> = {
  checking: 'Checking…',
  offline: 'Offline',
  'needs-pairing': 'Needs pairing',
  refused: 'Refused',
  'other-version': 'Other version',
  ready: 'Online',
}

/** A download, or the part that is left of one. One component for both, so that why a download failed stays here. */
function Download({
  machineUrl,
  model,
  on,
  following,
}: {
  machineUrl: string
  model: HiveModel
  on: ModelOnMachine
  /** Of the card, because this ends when the model is ready, which can be before the job tells its end */
  following: () => AbortSignal
}) {
  const [asked, setAsked] = useState(false)
  const [failure, setFailure] = useState<Failure | null>(null)
  if (failure && isOvertaken(failure, on)) setFailure(null)
  /** The last job that was cancelled from here, with the reason when that failed */
  const [cancelled, setCancelled] = useState<{ jobId: string; error?: string } | null>(null)
  const { jobId, percent } = on
  const name = model.name || model.id
  const stopped = on.stage === 'absent'
  const cancel = cancelled?.jobId === jobId ? cancelled : null
  const cancelling = cancel !== null && !cancel.error
  const error = stopped ? failure?.message : cancel?.error

  const goOn = async () => {
    setAsked(true)
    setFailure(null)
    const signal = following()
    let accepted: string | undefined
    try {
      await download(machineUrl, model.id, signal, (jobId) => {
        accepted = jobId
      })
    } catch (error) {
      if (signal.aborted) return
      const message = error instanceof Error ? error.message : 'It failed.'
      setFailure({ doing: 'download', jobId: accepted, message })
    }
    setAsked(false)
  }

  const stop = async (jobId: string) => {
    setCancelled({ jobId })
    try {
      // The machine then tells that the model is gone.
      await cancelJob(machineUrl, jobId)
    } catch (err) {
      setCancelled({ jobId, error: err instanceof Error ? err.message : 'Could not cancel.' })
    }
  }

  return (
    <div className="flex shrink-0 items-center gap-3">
      {error ? (
        <span role="alert" className="max-w-40 truncate text-xs text-red-300" title={error}>
          {error}
        </span>
      ) : (
        <span className="text-xs text-amber-300">
          {stopped ? `Stopped at ${percent ?? 0}%` : percent === undefined ? 'Downloading…' : `Downloading ${percent}%`}
        </span>
      )}
      {stopped && (
        <button
          type="button"
          onClick={goOn}
          disabled={asked}
          aria-label={`Go on with the download of ${name}`}
          className="h-9 min-w-16 rounded border border-[#33425c] px-3 text-[13px] hover:border-amber-400 disabled:opacity-60"
        >
          Go on
        </button>
      )}
      {!stopped && jobId && (
        <button
          type="button"
          onClick={() => stop(jobId)}
          disabled={cancelling}
          aria-label={`Cancel the download of ${name}`}
          className="h-9 min-w-16 rounded border border-[#33425c] px-3 text-[13px] text-red-300 hover:border-red-300 disabled:opacity-60"
        >
          {cancelling ? 'Cancelling…' : 'Cancel'}
        </button>
      )}
    </div>
  )
}

function Start({ machineUrl, model, on }: { machineUrl: string; model: HiveModel; on: ModelOnMachine }) {
  const following = useFollowing()
  const [asked, setAsked] = useState(false)
  // Of the last request from here. What became of a worker is told by the machine.
  const [failure, setFailure] = useState<Failure | null>(null)
  if (failure && isOvertaken(failure, on)) setFailure(null)

  const start = async () => {
    setAsked(true)
    setFailure(null)
    const signal = following()
    try {
      await startWorker(machineUrl, model.id, signal)
    } catch (error) {
      if (signal.aborted) return
      setFailure({ doing: 'start', message: error instanceof Error ? error.message : 'Failed to start' })
    }
    setAsked(false)
  }

  if (on.stage === 'running') {
    return <span className="shrink-0 rounded-sm bg-[#0c2a22] px-2 py-0.5 text-xs text-emerald-300">Running</span>
  }
  const starting = asked || on.stage === 'starting'
  const reason = starting ? undefined : (failure?.message ?? on.failure)
  return (
    <div className="flex shrink-0 items-center gap-3">
      {reason && (
        <span role="alert" className="max-w-40 truncate text-xs text-red-300" title={reason}>
          {reason}
        </span>
      )}
      <button
        type="button"
        onClick={start}
        disabled={starting}
        aria-label={`Start ${model.name || model.id}`}
        className="h-9 min-w-16 shrink-0 rounded border border-[#33425c] px-3 text-[13px] hover:border-amber-400 disabled:opacity-60"
      >
        {starting ? 'Starting…' : 'Start'}
      </button>
    </div>
  )
}

function MachineCard({ machine }: { machine: KnownMachine }) {
  const { state, snapshot } = machine
  const online = state.kind === 'ready'
  const following = useFollowing()
  const [removing, setRemoving] = useState(false)
  const [removeError, setRemoveError] = useState<string | null>(null)

  const remove = async () => {
    if (!window.confirm(`Remove ${machine.name} from this browser? rbee stream on the machine keeps running.`)) return
    setRemoving(true)
    setRemoveError(null)
    try {
      await removeMachine(machine)
    } catch (error) {
      setRemoveError(error instanceof Error ? error.message : 'Could not remove it.')
      setRemoving(false)
    }
  }

  const warning = workerWarning(snapshot?.devices)

  return (
    <article className="flex flex-col rounded-lg border border-border bg-card">
      <div className="flex items-start justify-between gap-3 px-5 pt-5 pb-4">
        <div className="flex min-w-0 flex-col gap-1">
          <h2 className="truncate font-mono text-lg font-medium">{machine.name}</h2>
          <span className="text-[13px] text-[#8794a8]">{machine.url.replace(/^https?:\/\//, '')}</span>
        </div>
        <span
          className={`flex shrink-0 items-center gap-1.5 text-[13px] ${online ? 'text-emerald-300' : 'text-muted-foreground'}`}
        >
          <span
            aria-hidden="true"
            className={`size-2 rounded-full ${online ? 'bg-emerald-500' : 'border-[1.5px] border-[#8794a8]'}`}
          />
          {STATE_LABEL[state.kind]}
        </span>
      </div>

      {online && snapshot && (
        <>
          <div className="flex flex-col gap-2.5 px-5 pb-4">
            {snapshot.devices.map((d) => (
              <div key={d.id} className="flex justify-between gap-3 text-sm">
                <span className="truncate">{d.name}</span>
                <span className="shrink-0 font-mono text-[13px] text-muted-foreground">
                  {d.vram_gb ? `${d.vram_gb} GB ${d.device_type === 'gpu' ? 'VRAM' : 'RAM'}` : d.device_type}
                </span>
              </div>
            ))}
            {warning && <span className="text-[13px] text-amber-200">On this machine {warning}</span>}
          </div>
          <div className="flex flex-col gap-1 border-t border-[#1c2638] px-5 py-4">
            <span className="mb-1.5 text-[13px] text-[#8794a8]">Models on this machine</span>
            {snapshot.models.length === 0 && (
              <span className="text-sm text-muted-foreground">
                None yet.{' '}
                <Link href="/models" className="text-amber-400 hover:text-amber-300">
                  Add a model
                </Link>
              </span>
            )}
            {snapshot.models.map((m) => {
              const on = modelOn(snapshot, m.id)
              return (
                <div key={m.id} className="flex min-h-12 items-center justify-between gap-3">
                  <div className="flex min-w-0 flex-col gap-0.5">
                    <span className="truncate text-[15px]">{m.name || m.id}</span>
                    <span className="font-mono text-xs text-[#8794a8]">
                      {quantOf(m.id.split(':')[1] ?? '') ?? 'GGUF'} · {formatBytes(m.size)}
                    </span>
                  </div>
                  {on.stage === 'downloading' || on.stage === 'absent' ? (
                    <Download machineUrl={machine.url} model={m} on={on} following={following} />
                  ) : (
                    <Start machineUrl={machine.url} model={m} on={on} />
                  )}
                </div>
              )
            })}
          </div>
        </>
      )}
      {state.kind === 'needs-pairing' && (
        <div className="px-5 pb-5">
          <PairForm hiveUrl={machine.url} again={state.again} onPaired={() => reconnect(machine.url)} />
        </div>
      )}
      {(state.kind === 'refused' || state.kind === 'other-version') && (
        <p className="px-5 pb-5 text-sm leading-relaxed text-red-200">
          {state.kind === 'refused' ? <RefusedWebsite /> : state.message}
        </p>
      )}
      {state.kind === 'offline' && (
        <div className="flex flex-col gap-2.5 px-5 pb-5 text-sm text-muted-foreground">
          <p className="leading-relaxed">Start rbee stream on this machine and it shows up here again.</p>
          <code className="self-start rounded border border-[#1c2638] bg-[#0a111e] px-3 py-2 font-mono text-[13px] text-foreground">
            rbee hive start
          </code>
        </div>
      )}

      <div className="mt-auto flex items-center justify-end gap-3 border-t border-[#1c2638] px-5 py-2.5">
        {removeError && (
          <span role="alert" className="min-w-0 text-[13px] break-words text-red-300">
            {removeError}
          </span>
        )}
        <button
          type="button"
          onClick={remove}
          disabled={removing}
          className="min-h-11 px-1 text-[13px] text-muted-foreground hover:text-red-300 disabled:opacity-60"
        >
          {removing ? 'Removing…' : 'Remove'}
        </button>
      </div>
    </article>
  )
}

export function MachinesDashboard() {
  const { machines, ready } = useMachines()

  const totalGpuGb = ready
    .flatMap((m) => m.snapshot?.devices ?? [])
    .filter((d) => d.device_type === 'gpu')
    .reduce((sum, d) => sum + (d.vram_gb ?? 0), 0)

  return (
    <div className="mx-auto flex max-w-7xl flex-col gap-8 px-4 pt-12 pb-20 sm:px-8">
      <div className="flex flex-wrap items-end justify-between gap-6">
        <div className="flex flex-col gap-2">
          <h1 className="text-4xl font-semibold tracking-[-0.025em]">My machines</h1>
          <p className="text-[17px] text-muted-foreground">
            Live from rbee stream on each machine. This page talks to them directly.
          </p>
        </div>
        <div className="flex flex-wrap gap-2.5">
          <Link href="/models" className="rounded border border-input px-4.5 py-3 hover:border-amber-400">
            Add a model
          </Link>
          <Link
            href="/connect"
            className="rounded bg-primary px-4.5 py-3 font-semibold text-primary-foreground hover:bg-amber-400"
          >
            Connect a machine
          </Link>
        </div>
      </div>

      {machines.length === 0 ? (
        <div className="flex flex-col items-start gap-4 rounded-lg border border-dashed border-[#33425c] bg-muted p-10">
          <h2 className="text-xl font-semibold">No machines yet</h2>
          <p className="max-w-xl leading-relaxed text-muted-foreground">
            Install rbee stream on a computer with a GPU, connect it here, and you can install and start models on it
            from any page of this site.
          </p>
          <Link
            href="/connect"
            className="rounded bg-primary px-4.5 py-3 font-semibold text-primary-foreground hover:bg-amber-400"
          >
            Connect your first machine
          </Link>
        </div>
      ) : (
        <>
          <dl className="grid grid-cols-[repeat(auto-fit,minmax(200px,1fr))] gap-4">
            <div className="flex flex-col gap-1.5 rounded-md border border-border bg-card px-5 py-4">
              <dt className="text-[13px] text-[#8794a8]">Machines online</dt>
              <dd className="text-3xl font-semibold">
                {ready.length} <span className="text-[15px] font-normal text-[#8794a8]">of {machines.length}</span>
              </dd>
            </div>
            <div className="flex flex-col gap-1.5 rounded-md border border-border bg-card px-5 py-4">
              <dt className="text-[13px] text-[#8794a8]">GPU memory online</dt>
              <dd className="text-3xl font-semibold">{totalGpuGb} GB</dd>
            </div>
          </dl>
          <div className="grid grid-cols-[repeat(auto-fill,minmax(340px,1fr))] items-start gap-5">
            {machines.map((m) => (
              <MachineCard key={m.id} machine={m} />
            ))}
          </div>
        </>
      )}
    </div>
  )
}

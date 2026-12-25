'use client'

import { cancelJob, type HiveModel, listModels, needsPairing, quantOf, spawnWorker } from '@rbee/client'
import Link from 'next/link'
import { useCallback, useEffect, useState } from 'react'
import { formatBytes } from '@/lib/format-bytes'
import { isUsable, type Machine, type MachineStatus, removeMachine, useMachines } from '@/lib/useMachines'
import { workerWarning } from '@/lib/workers'
import { PairForm } from './PairForm'

/** How often a list with a running download is read again. */
const DOWNLOAD_POLL_MS = 3000

function Download({
  machineUrl,
  model,
  onCancelled,
}: {
  machineUrl: string
  model: HiveModel
  onCancelled: () => void
}) {
  const [cancelling, setCancelling] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const { job_id } = model

  const cancel = async (jobId: string) => {
    setCancelling(true)
    setError(null)
    try {
      await cancelJob(machineUrl, jobId)
      onCancelled()
    } catch (err) {
      setError(err instanceof Error ? err.message : 'Could not cancel.')
      setCancelling(false)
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
          {model.percent == null ? 'Downloading…' : `Downloading ${Math.round(model.percent)}%`}
        </span>
      )}
      {job_id && (
        <button
          type="button"
          onClick={() => cancel(job_id)}
          disabled={cancelling}
          aria-label={`Cancel the download of ${model.name || model.id}`}
          className="h-9 min-w-16 rounded border border-[#33425c] px-3 text-[13px] text-red-300 hover:border-red-300 disabled:opacity-60"
        >
          {cancelling ? 'Cancelling…' : 'Cancel'}
        </button>
      )}
    </div>
  )
}

function MachineCard({
  machine,
  status,
  onRefresh,
}: {
  machine: Machine
  status: MachineStatus | undefined
  onRefresh: () => void
}) {
  const { pairing, otherVersion } = status ?? {}
  // "Online" here means online and willing to take orders from this page.
  const online = isUsable(status)
  const [models, setModels] = useState<HiveModel[] | null>(null)
  const [modelsError, setModelsError] = useState<string | null>(null)
  const [removing, setRemoving] = useState(false)
  const [removeError, setRemoveError] = useState<string | null>(null)
  const [starting, setStarting] = useState<Record<string, 'starting' | 'started' | string>>({})

  const loadModels = useCallback(async () => {
    try {
      setModels(await listModels(machine.url))
      setModelsError(null)
    } catch (error) {
      if (needsPairing(error)) onRefresh()
      else setModelsError(error instanceof Error ? error.message : 'Could not list models.')
    }
  }, [machine.url, onRefresh])

  useEffect(() => {
    if (online) void loadModels()
  }, [online, loadModels])

  const downloading = models?.some((m) => m.state === 'downloading')
  useEffect(() => {
    if (!online || !downloading) return
    const timer = setInterval(() => void loadModels(), DOWNLOAD_POLL_MS)
    return () => clearInterval(timer)
  }, [online, downloading, loadModels])

  const start = async (model: HiveModel) => {
    setStarting((s) => ({ ...s, [model.id]: 'starting' }))
    try {
      const outcome = await spawnWorker(machine.url, model.id)
      setStarting((s) => ({
        ...s,
        [model.id]: outcome.end === 'done' ? 'started' : outcome.end === 'failed' ? outcome.message : 'Cancelled',
      }))
    } catch (error) {
      setStarting((s) => ({ ...s, [model.id]: error instanceof Error ? error.message : 'Failed to start' }))
    }
  }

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

  const devices = status?.devices ?? []
  const warning = workerWarning(devices)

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
          {pairing
            ? 'Needs pairing'
            : otherVersion
              ? 'Other version'
              : status == null || status.online === null
                ? 'Checking…'
                : online
                  ? 'Online'
                  : 'Offline'}
        </span>
      </div>

      {online ? (
        <>
          <div className="flex flex-col gap-2.5 px-5 pb-4">
            {devices.map((d) => (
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
            {modelsError && <span className="text-sm text-red-300">{modelsError}</span>}
            {models === null && !modelsError && <span className="text-sm text-muted-foreground">Loading…</span>}
            {models?.length === 0 && (
              <span className="text-sm text-muted-foreground">
                None yet.{' '}
                <Link href="/models" className="text-amber-400 hover:text-amber-300">
                  Add a model
                </Link>
              </span>
            )}
            {models?.map((m) => {
              const s = starting[m.id]
              return (
                <div key={m.id} className="flex min-h-12 items-center justify-between gap-3">
                  <div className="flex min-w-0 flex-col gap-0.5">
                    <span className="truncate text-[15px]">{m.name || m.id}</span>
                    <span className="font-mono text-xs text-[#8794a8]">
                      {quantOf(m.id.split(':')[1] ?? '') ?? 'GGUF'} · {formatBytes(m.size)}
                    </span>
                  </div>
                  {m.state === 'downloading' ? (
                    <Download machineUrl={machine.url} model={m} onCancelled={loadModels} />
                  ) : s === 'started' ? (
                    <span className="shrink-0 rounded-sm bg-[#0c2a22] px-2 py-0.5 text-xs text-emerald-300">
                      Started
                    </span>
                  ) : s && s !== 'starting' ? (
                    <span className="max-w-40 shrink-0 truncate text-xs text-red-300" title={s}>
                      {s}
                    </span>
                  ) : (
                    <button
                      type="button"
                      onClick={() => start(m)}
                      disabled={s === 'starting'}
                      aria-label={`Start ${m.name || m.id}`}
                      className="h-9 min-w-16 shrink-0 rounded border border-[#33425c] px-3 text-[13px] hover:border-amber-400 disabled:opacity-60"
                    >
                      {s === 'starting' ? 'Starting…' : 'Start'}
                    </button>
                  )}
                </div>
              )
            })}
          </div>
        </>
      ) : pairing ? (
        <div className="px-5 pb-5">
          {pairing === 'origin_not_allowed' ? (
            <p className="text-sm leading-relaxed text-red-200">
              This machine doesn’t accept requests from this website. Add this site’s address to{' '}
              <code className="font-mono">RBEE_ALLOWED_ORIGINS</code> of the rbee-hive there.
            </p>
          ) : (
            <PairForm hiveUrl={machine.url} reason={pairing} onPaired={onRefresh} />
          )}
        </div>
      ) : otherVersion ? (
        <p className="px-5 pb-5 text-sm leading-relaxed text-red-200">{otherVersion}</p>
      ) : (
        <div className="flex flex-col gap-2.5 px-5 pb-5 text-sm text-muted-foreground">
          {status?.online === false && (
            <>
              <p className="leading-relaxed">Start rbee stream on this machine and it shows up here again.</p>
              <code className="self-start rounded border border-[#1c2638] bg-[#0a111e] px-3 py-2 font-mono text-[13px] text-foreground">
                rbee-hive
              </code>
            </>
          )}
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
  const { machines, status, onlineCount, refresh } = useMachines()

  const totalGpuGb = machines
    .filter((m) => isUsable(status[m.id]))
    .flatMap((m) => status[m.id]?.devices ?? [])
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
                {onlineCount} <span className="text-[15px] font-normal text-[#8794a8]">of {machines.length}</span>
              </dd>
            </div>
            <div className="flex flex-col gap-1.5 rounded-md border border-border bg-card px-5 py-4">
              <dt className="text-[13px] text-[#8794a8]">GPU memory online</dt>
              <dd className="text-3xl font-semibold">{totalGpuGb} GB</dd>
            </div>
          </dl>
          <div className="grid grid-cols-[repeat(auto-fill,minmax(340px,1fr))] items-start gap-5">
            {machines.map((m) => (
              <MachineCard key={m.id} machine={m} status={status[m.id]} onRefresh={refresh} />
            ))}
          </div>
        </>
      )}
    </div>
  )
}

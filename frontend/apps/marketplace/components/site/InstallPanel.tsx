'use client'

// "Install on a machine" panel for a HuggingFace model page.
// Picks the GGUF file that suits the chosen machine, sends model_download for exactly that file
// to the machine's rbee-hive, and streams its progress here. The download goes on when the page is left.
import { cancelJob, followJob, LostConnectionError, spawnWorker, startDownload } from '@rbee/client'
import Link from 'next/link'
import { useEffect, useState } from 'react'
import { modelFamily, track } from '@/lib/analytics'
import { formatBytes } from '@/lib/format'
import {
  GATED_NOTE,
  type GgufFile,
  type GgufFiles,
  memoryForGb,
  obstacleTo,
  otherVersionsHref,
  pickGgufFile,
} from '@/lib/gguf'
import type { HuggingFaceModel } from '@/lib/huggingface'
import { useFollowing } from '@/lib/useFollowing'
import { type Failure, isOvertaken, type Machine, modelOn, useMachines } from '@/lib/useMachines'
import { modelMemory, workerWarning } from '@/lib/workers'

/** What was asked of which machine. `model` is "org/repo:file.gguf". */
interface Order {
  machine: Machine
  model: string
}

/** The last request from this page, while it runs and after it. What the machine has is told by the machine. */
interface Request extends Order {
  doing?: Failure['doing']
  /** Of the download, once the machine accepted it */
  jobId?: string
  failure?: Failure
}

const MAX_LOG_LINES = 8

export function InstallPanel({
  model,
  files,
}: {
  model: HuggingFaceModel
  /** null when they could not be loaded */
  files: GgufFiles | null
}) {
  const whole = files?.whole ?? []
  const obstacle = obstacleTo(model.architecture, files)
  const { machines, ready } = useMachines()
  const unpaired = machines.filter((m) => m.state.kind === 'needs-pairing')
  const refusing = machines.flatMap(({ id, name, state }) => ('message' in state ? [{ id, name, ...state }] : []))
  const checking = machines.some((m) => m.state.kind === 'checking')
  const [chosenId, setChosenId] = useState<string | null>(null)
  const [chosenPath, setChosenPath] = useState<string | null>(null) // null = pick for the machine
  const [request, setRequest] = useState<Request | null>(null)
  const [cancelling, setCancelling] = useState(false)
  const [cancelError, setCancelError] = useState<{ jobId: string; message: string } | null>(null)
  const [log, setLog] = useState<string[]>([])
  const following = useFollowing()

  if (request?.failure) {
    const { machine, model, failure } = request
    const { snapshot } = machines.find((m) => m.id === machine.id) ?? {}
    if (isOvertaken(failure, modelOn(snapshot, model))) setRequest({ machine, model })
  }

  // The machine of a request stays chosen when it goes offline, so that the outcome stays on screen.
  const chosen =
    ready.find((m) => m.id === chosenId) ??
    machines.find((m) => m.id === chosenId && m.id === request?.machine.id) ??
    ready[0]
  const chosenMemory = modelMemory(chosen?.snapshot?.devices)?.gb
  const idOf = (f: GgufFile) => `${model.id}:${f.path}`
  const file =
    whole.find((f) => f.path === chosenPath) ??
    // What was ordered stays chosen on its machine, also when the memory it reports changes.
    whole.find((f) => request?.machine.id === chosen?.id && idOf(f) === request?.model) ??
    // What the machine has or gets already, also from the CLI or before this page was left.
    whole.find((f) => modelOn(chosen?.snapshot, idOf(f)).stage !== 'absent') ??
    // Else what it has a part of
    whole.find((f) => modelOn(chosen?.snapshot, idOf(f)).percent !== undefined) ??
    pickGgufFile(whole, chosenMemory)
  const smallest = whole[0]
  const warning = workerWarning(chosen?.snapshot?.devices)

  const busy = request?.doing !== undefined
  // What happened to another machine or version says nothing about the one that is chosen now.
  const mine = file && request?.machine.id === chosen?.id && request?.model === idOf(file) ? request : null
  const on = modelOn(chosen?.snapshot, file ? idOf(file) : '')
  const live = chosen?.state.kind === 'ready'
  const doing = mine?.doing && (mine.doing === 'download' ? 'downloading' : 'starting')
  // What a machine was doing when it was lost, it may do no more. What it had, it has.
  const stage = live ? (doing ?? on.stage) : on.stage === 'ready' ? 'ready' : 'absent'
  const jobId = mine?.jobId ?? on.jobId
  const failure = stage === 'absent' || stage === 'ready' ? (mine?.failure?.message ?? on.failure) : undefined
  const notCancelled = stage === 'downloading' && cancelError?.jobId === jobId ? cancelError?.message : undefined
  const error =
    chosen?.state.kind === 'offline'
      ? `Lost the connection to ${chosen.name}. What it does shows here again when it answers.`
      : (failure ?? notCancelled)

  const deadEnd = obstacle?.kind === 'no-gguf'
  // biome-ignore lint/correctness/useExhaustiveDependencies: count again when the page shows another model
  useEffect(() => {
    if (deadEnd) track('model_no_gguf_deadend')
  }, [deadEnd, model.id])

  if (obstacle) {
    return (
      <div className="flex flex-col gap-2 rounded-lg border border-border bg-card p-5">
        <h2 className="text-lg font-semibold">Install on a machine</h2>
        <p className="text-sm leading-relaxed text-muted-foreground">
          {obstacle.message}{' '}
          {(obstacle.kind === 'no-gguf' || obstacle.kind === 'split') && (
            <Link href={otherVersionsHref(model.id)} className="text-amber-400 hover:text-amber-300">
              {obstacle.kind === 'split' ? 'Look for another version' : 'Look for a GGUF version'}
            </Link>
          )}
        </p>
      </div>
    )
  }

  if (machines.length === 0) {
    return (
      <div className="flex flex-col gap-3 rounded-lg border border-border bg-card p-5">
        <h2 className="text-lg font-semibold">Install on a machine</h2>
        <p className="text-sm leading-relaxed text-muted-foreground">
          Connect a computer with a GPU and you can install this model on it from here.
        </p>
        <Link
          href="/connect"
          data-event="model_no_machine_cta"
          className="self-start rounded bg-primary px-4 py-2.5 font-semibold text-primary-foreground hover:bg-amber-400"
        >
          Connect a machine
        </Link>
      </div>
    )
  }

  const pushLog = (message: string, percent?: number) => {
    const line = percent === undefined ? message : `${message} (${Math.round(percent)}%)`
    setLog((prev) => [...prev, line].slice(-MAX_LOG_LINES))
  }

  /** Do something on a machine and follow it. The machine tells what it has afterwards; an error is told here. */
  const follow = async (order: Order, doing: Failure['doing'], work: (signal: AbortSignal) => Promise<void>) => {
    // Without this, the first machine of the list is chosen, and that can become another one.
    setChosenId(order.machine.id)
    setLog([])
    setCancelError(null)
    setRequest({ ...order, doing })
    const signal = following()
    try {
      await work(signal)
      setRequest(order)
    } catch (error) {
      if (signal.aborted) return
      // The machine had accepted the job, and tells what became of it when it answers again.
      if (error instanceof LostConnectionError) return setRequest(order)
      track(doing === 'download' ? 'model_download_fail' : 'worker_spawn_fail', 'error')
      const message = error instanceof Error ? error.message : 'It failed.'
      setRequest((last) => ({ ...order, failure: { doing, jobId: last?.jobId, message } }))
    }
  }

  const install = (order: Order) =>
    follow(order, 'download', async (signal) => {
      const family = modelFamily(model.id)
      track('model_download_start', family)
      const { url } = order.machine
      const jobId = await startDownload(url, order.model)
      setRequest({ ...order, doing: 'download', jobId })
      const outcome = await followJob(url, jobId, pushLog, signal)
      if (outcome.end === 'failed') throw new Error(outcome.message)
      if (outcome.end === 'done') track('model_download_done', family)
      else track('model_download_fail', 'cancelled')
    })

  const start = (order: Order) =>
    follow(order, 'start', async (signal) => {
      track('worker_spawn_start')
      const outcome = await spawnWorker(order.machine.url, order.model, pushLog, signal)
      if (outcome.end === 'failed') throw new Error(outcome.message)
      if (outcome.end === 'cancelled') throw new Error('It was stopped on the machine.')
      track('worker_spawn_done')
    })

  const cancel = async ({ url }: Machine, jobId: string) => {
    setCancelling(true)
    setCancelError(null)
    try {
      await cancelJob(url, jobId)
    } catch (error) {
      setCancelError({ jobId, message: error instanceof Error ? error.message : 'Could not cancel.' })
    }
    setCancelling(false)
  }

  return (
    <div className="flex flex-col gap-5 rounded-lg border border-border bg-card p-5">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h2 className="text-lg font-semibold">Install on a machine</h2>
        {smallest && (
          <span className="text-sm text-muted-foreground">
            {whole.length} {whole.length === 1 ? 'version' : 'versions'}, from {formatBytes(smallest.size)}
          </span>
        )}
      </div>

      {model.gated && (
        <p className="text-sm text-amber-200">
          {GATED_NOTE}{' '}
          <a href={model.url} target="_blank" rel="noopener noreferrer" className="text-amber-400 hover:text-amber-300">
            Its terms on HuggingFace
          </a>
        </p>
      )}

      {unpaired.length > 0 && (
        <p className="text-sm text-muted-foreground">
          {unpaired.map((m) => m.name).join(', ')} {unpaired.length === 1 ? 'needs' : 'need'} pairing first.{' '}
          <Link href="/machines" className="text-amber-400 hover:text-amber-300">
            Pair on My machines
          </Link>
        </p>
      )}

      {refusing.map(({ id, name, message }) => (
        <p key={id} className="text-sm text-muted-foreground">
          {name}: {message}
        </p>
      ))}

      {ready.length === 0 ? (
        checking ? (
          <p className="text-sm text-muted-foreground">Looking for your machines…</p>
        ) : unpaired.length > 0 || refusing.length > 0 ? null : (
          <p className="text-sm text-muted-foreground">
            None of your machines are online right now.{' '}
            <Link href="/machines" className="text-amber-400 hover:text-amber-300">
              Check My machines
            </Link>
          </p>
        )
      ) : (
        <fieldset disabled={busy} className="flex flex-col gap-2.5">
          <legend className="mb-2.5 text-[13px] text-[#8794a8]">Machine</legend>
          <div className="grid grid-cols-[repeat(auto-fill,minmax(240px,1fr))] gap-2.5">
            {ready.map((m) => {
              const mem = modelMemory(m.snapshot?.devices)
              const fits = smallest && mem ? mem.gb >= memoryForGb(smallest) : null
              const selected = chosen?.id === m.id
              return (
                <label
                  key={m.id}
                  className={`flex min-h-11 cursor-pointer items-center gap-3 rounded-md border px-3.5 py-3 ${
                    selected ? 'border-primary bg-[#1a1f22]' : 'border-border hover:border-input'
                  }`}
                >
                  <input
                    type="radio"
                    name="machine"
                    checked={selected}
                    onChange={() => setChosenId(m.id)}
                    className="size-[18px] accent-amber-500"
                  />
                  <span className="flex min-w-0 flex-1 flex-col gap-0.5">
                    <span className="truncate font-mono text-sm">{m.name}</span>
                    {mem && (
                      <span className="text-[13px] text-[#8794a8]">
                        {mem.gb} GB {mem.onGpu ? 'GPU' : 'RAM, CPU only'}
                      </span>
                    )}
                  </span>
                  {fits !== null && (
                    <span className={`text-xs ${fits ? 'text-emerald-300' : 'text-red-300'}`}>
                      {fits ? 'Fits' : 'Too small'}
                    </span>
                  )}
                </label>
              )
            })}
          </div>
        </fieldset>
      )}

      {ready.length > 0 && file && (
        <label className="flex flex-wrap items-center gap-3 text-sm">
          <span className="text-[#8794a8]">Version</span>
          <select
            value={file.path}
            disabled={busy}
            onChange={(e) => setChosenPath(e.target.value)}
            className="h-10 rounded border border-input bg-[#0a111e] px-3 font-mono text-sm"
          >
            {whole.map((f) => (
              <option key={f.path} value={f.path}>
                {f.quant ?? f.path} · {formatBytes(f.size)} · needs ≈{memoryForGb(f)} GB
              </option>
            ))}
          </select>
          {chosenMemory !== undefined && memoryForGb(file) > chosenMemory && (
            <span className="text-red-300">Too big for {chosen?.name}</span>
          )}
        </label>
      )}

      {files && files.split.length > 0 && (
        <p className="text-[13px] text-[#8794a8]">
          Not offered: {files.split.join(', ')}. Their files are split into parts, and rbee loads only whole files.
        </p>
      )}

      {warning && chosen && (
        <p className="text-sm text-amber-200">
          {chosen.name}: {warning}
        </p>
      )}

      {chosen && file && (
        <div className="flex flex-wrap items-center gap-3">
          {stage === 'absent' && live && (
            <button
              type="button"
              onClick={() => install({ machine: chosen, model: idOf(file) })}
              className="min-h-12 rounded bg-primary px-5 font-semibold text-primary-foreground hover:bg-amber-400"
            >
              {on.percent === undefined
                ? `Install on ${chosen.name}`
                : `Go on with the download to ${chosen.name} (${on.percent}% is there)`}
            </button>
          )}
          {stage === 'downloading' && (
            <>
              <span className="text-amber-300">
                Downloading to {chosen.name}…{on.percent !== undefined && ` ${on.percent}%`}
              </span>
              {jobId && (
                <button
                  type="button"
                  onClick={() => cancel(chosen, jobId)}
                  disabled={cancelling}
                  className="min-h-11 rounded border border-[#33425c] px-4 text-red-300 hover:border-red-300 disabled:opacity-60"
                >
                  {cancelling ? 'Cancelling…' : 'Cancel'}
                </button>
              )}
              <span className="text-[13px] text-[#8794a8]">It goes on when you leave this page.</span>
            </>
          )}
          {stage === 'ready' && (
            <>
              <span className="text-emerald-300">Downloaded to {chosen.name}.</span>
              {live && (
                <button
                  type="button"
                  onClick={() => start({ machine: chosen, model: idOf(file) })}
                  className="min-h-12 rounded bg-primary px-5 font-semibold text-primary-foreground hover:bg-amber-400"
                >
                  Start it
                </button>
              )}
            </>
          )}
          {stage === 'starting' && <span className="text-amber-300">Starting on {chosen.name}…</span>}
          {stage === 'running' && (
            <span className="text-emerald-300">
              Running on {chosen.name}.{' '}
              <Link href="/machines" className="text-amber-400 hover:text-amber-300">
                See My machines
              </Link>
            </span>
          )}
        </div>
      )}

      {error && (
        <p role="alert" className="rounded border border-[#5c2a2a] bg-[#2a1414] px-4 py-3 text-sm text-red-200">
          {error}
        </p>
      )}

      {mine && stage !== 'absent' && log.length > 0 && (
        <div
          aria-live="polite"
          className="flex flex-col rounded border border-[#1c2638] bg-[#0a111e] px-3.5 py-3 font-mono text-xs leading-relaxed text-[#8794a8]"
        >
          {log.map((line, i) => (
            <span key={`${i}-${line}`} className={`break-all ${i === log.length - 1 ? 'text-[#cdd5e1]' : ''}`}>
              {line}
            </span>
          ))}
        </div>
      )}
    </div>
  )
}

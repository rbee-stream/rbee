'use client'

// "Install on a machine" panel for a HuggingFace model page.
// Picks the GGUF file that suits the chosen machine, sends model_download for exactly that file
// to the machine's rbee-hive, and streams its progress here.
import { downloadModel, spawnWorker } from '@rbee/client'
import Link from 'next/link'
import { useEffect, useRef, useState } from 'react'
import { modelFamily, track } from '@/lib/analytics'
import { formatBytes } from '@/lib/format-bytes'
import { type GgufFile, type GgufFiles, memoryForGb, obstacleTo, otherVersionsHref, pickGgufFile } from '@/lib/gguf'
import type { HuggingFaceModel } from '@/lib/huggingface'
import { isUsable, type Machine, useMachines } from '@/lib/useMachines'
import { modelMemory, workerWarning } from '@/lib/workers'

/** What was asked of which machine. `model` is "org/repo:file.gguf". */
interface Order {
  machine: Machine
  model: string
}

type Phase =
  | { kind: 'idle' }
  | ({ kind: 'downloading' | 'downloaded' | 'starting' | 'started' } & Order)
  | ({ kind: 'failed'; message: string } & Order)

const IDLE: Phase = { kind: 'idle' }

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
  const { machines, status } = useMachines()
  // Machines that are up and accept orders from this browser.
  const online = machines.filter((m) => isUsable(status[m.id]))
  const unpaired = machines.filter((m) => status[m.id]?.online && status[m.id]?.pairing)
  const otherVersions = machines.filter((m) => status[m.id]?.otherVersion)
  const [chosenId, setChosenId] = useState<string | null>(null)
  const [chosenPath, setChosenPath] = useState<string | null>(null) // null = pick for the machine
  const [phase, setPhase] = useState<Phase>(IDLE)
  const [log, setLog] = useState<string[]>([])
  const abortRef = useRef<AbortController | null>(null)

  const order = phase.kind === 'idle' ? undefined : phase
  // The machine of an order stays chosen when it goes offline, so that the outcome stays on screen.
  const chosen =
    online.find((m) => m.id === chosenId) ?? (order?.machine.id === chosenId ? order?.machine : undefined) ?? online[0]
  const chosenDevices = chosen ? (status[chosen.id]?.devices ?? []) : []
  const chosenMemory = chosen ? modelMemory(chosenDevices).gb : undefined
  const idOf = (f: GgufFile) => `${model.id}:${f.path}`
  const file =
    whole.find((f) => f.path === chosenPath) ??
    // What was ordered stays chosen on its machine, also when the memory it reports changes.
    whole.find((f) => order?.machine.id === chosen?.id && idOf(f) === order?.model) ??
    pickGgufFile(whole, chosenMemory)
  const smallest = whole[0]
  const warning = workerWarning(chosenDevices)

  const busy = phase.kind === 'downloading' || phase.kind === 'starting'
  // What happened to another machine or version says nothing about the one that is chosen now.
  const shown = busy || (order && file && order.machine.id === chosen?.id && order.model === idOf(file)) ? phase : IDLE

  useEffect(() => () => abortRef.current?.abort(), [])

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

  const install = async () => {
    if (!chosen || !file) return
    const order: Order = { machine: chosen, model: idOf(file) }
    // Without this, the first machine of the list is chosen, and that can become another one.
    setChosenId(chosen.id)
    const controller = new AbortController()
    abortRef.current = controller
    setLog([])
    setPhase({ kind: 'downloading', ...order })
    const family = modelFamily(model.id)
    track('model_download_start', family)
    try {
      const outcome = await downloadModel(order.machine.url, order.model, pushLog, controller.signal)
      if (outcome.end === 'done') track('model_download_done', family)
      else track('model_download_fail', outcome.end === 'cancelled' ? 'cancelled' : 'error')
      if (outcome.end === 'done') setPhase({ kind: 'downloaded', ...order })
      else if (outcome.end === 'cancelled') setPhase(IDLE)
      else setPhase({ kind: 'failed', message: outcome.message, ...order })
    } catch (error) {
      track('model_download_fail', 'error')
      setPhase({ kind: 'failed', message: error instanceof Error ? error.message : 'Download failed.', ...order })
    }
  }

  const start = async ({ machine, model }: Order) => {
    const order: Order = { machine, model }
    setPhase({ kind: 'starting', ...order })
    track('worker_spawn_start')
    try {
      const outcome = await spawnWorker(machine.url, model, pushLog)
      if (outcome.end === 'done') track('worker_spawn_done')
      else track('worker_spawn_fail', 'error')
      setPhase(
        outcome.end === 'done'
          ? { kind: 'started', ...order }
          : { kind: 'failed', message: outcome.end === 'failed' ? outcome.message : 'Cancelled.', ...order },
      )
    } catch (error) {
      track('worker_spawn_fail', 'error')
      const message = error instanceof Error ? error.message : 'Could not start the model.'
      setPhase({ kind: 'failed', message, ...order })
    }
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
          This model is gated: accept its terms{' '}
          <a href={model.url} target="_blank" rel="noopener noreferrer" className="text-amber-400 hover:text-amber-300">
            on HuggingFace
          </a>{' '}
          first, and start rbee-hive with a token of that account in <code>HF_TOKEN</code>.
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

      {otherVersions.map((m) => (
        <p key={m.id} className="text-sm text-muted-foreground">
          {m.name}: {status[m.id]?.otherVersion}
        </p>
      ))}

      {online.length === 0 ? (
        unpaired.length === 0 &&
        otherVersions.length === 0 && (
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
            {online.map((m) => {
              const mem = modelMemory(status[m.id]?.devices ?? [])
              const fits = smallest ? mem.gb >= memoryForGb(smallest) : null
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
                    <span className="text-[13px] text-[#8794a8]">
                      {mem.gb} GB {mem.onGpu ? 'GPU' : 'RAM, CPU only'}
                    </span>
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

      {online.length > 0 && file && (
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

      {(online.length > 0 || shown.kind !== 'idle') && (
        <div className="flex flex-wrap items-center gap-3">
          {(shown.kind === 'idle' || shown.kind === 'failed') && online.some((m) => m.id === chosen?.id) && (
            <button
              type="button"
              onClick={install}
              className="min-h-12 rounded bg-primary px-5 font-semibold text-primary-foreground hover:bg-amber-400"
            >
              Install on {chosen?.name}
            </button>
          )}
          {shown.kind === 'downloading' && (
            <>
              <span className="text-amber-300">Downloading to {shown.machine.name}…</span>
              <button
                type="button"
                onClick={() => abortRef.current?.abort()}
                className="min-h-11 rounded border border-[#33425c] px-4 text-red-300 hover:border-red-300"
              >
                Cancel
              </button>
            </>
          )}
          {shown.kind === 'downloaded' && (
            <>
              <span className="text-emerald-300">Downloaded to {shown.machine.name}.</span>
              <button
                type="button"
                onClick={() => start(shown)}
                className="min-h-12 rounded bg-primary px-5 font-semibold text-primary-foreground hover:bg-amber-400"
              >
                Start it
              </button>
            </>
          )}
          {shown.kind === 'starting' && <span className="text-amber-300">Starting on {shown.machine.name}…</span>}
          {shown.kind === 'started' && (
            <span className="text-emerald-300">
              Running on {shown.machine.name}.{' '}
              <Link href="/machines" className="text-amber-400 hover:text-amber-300">
                See My machines
              </Link>
            </span>
          )}
        </div>
      )}

      {shown.kind === 'failed' && (
        <p role="alert" className="rounded border border-[#5c2a2a] bg-[#2a1414] px-4 py-3 text-sm text-red-200">
          {shown.message}
        </p>
      )}

      {shown.kind !== 'idle' && log.length > 0 && (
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

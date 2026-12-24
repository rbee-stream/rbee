'use client'

// "Install on a machine" panel for a HuggingFace model page.
// Picks the GGUF file that suits the chosen machine, sends model_download for exactly that file
// to the machine's rbee-hive, and streams its progress here.
import { downloadModel, spawnWorker, usableMemoryGb, workerBackendFor } from '@rbee/client'
import Link from 'next/link'
import { useEffect, useRef, useState } from 'react'
import { modelFamily, track } from '@/lib/analytics'
import { type GgufFile, memoryForGb, pickGgufFile } from '@/lib/gguf'
import { useMachines } from '@/lib/useMachines'

type Phase =
  | { kind: 'idle' }
  | { kind: 'downloading' }
  | { kind: 'downloaded' }
  | { kind: 'starting' }
  | { kind: 'started' }
  | { kind: 'failed'; message: string }

const MAX_LOG_LINES = 8

const formatGb = (bytes: number) => `${(bytes / 1024 ** 3).toFixed(bytes < 10 * 1024 ** 3 ? 2 : 1)} GB`

export function InstallPanel({
  modelId,
  modelName,
  files,
  filesUnknown = false,
}: {
  modelId: string
  modelName: string
  /** GGUF files in the repo, smallest first. Empty when the repo has none. */
  files: GgufFile[]
  /** True when the file list couldn't be fetched, so an empty `files` says nothing about the repo. */
  filesUnknown?: boolean
}) {
  const { machines, status } = useMachines()
  // Machines that are up and accept orders from this browser.
  const online = machines.filter((m) => status[m.id]?.online && !status[m.id]?.pairing)
  const unpaired = machines.filter((m) => status[m.id]?.online && status[m.id]?.pairing)
  const [chosenId, setChosenId] = useState<string | null>(null)
  const [chosenPath, setChosenPath] = useState<string | null>(null) // null = pick for the machine
  const [phase, setPhase] = useState<Phase>({ kind: 'idle' })
  const [log, setLog] = useState<string[]>([])
  const abortRef = useRef<AbortController | null>(null)

  const chosen = online.find((m) => m.id === chosenId) ?? online[0]
  const chosenMemory = chosen ? usableMemoryGb(status[chosen.id]?.devices ?? []).gb : undefined
  const file = files.find((f) => f.path === chosenPath) ?? pickGgufFile(files, chosenMemory)
  const smallest = files[0]

  useEffect(() => () => abortRef.current?.abort(), [])

  const deadEnd = files.length === 0 && !filesUnknown
  // biome-ignore lint/correctness/useExhaustiveDependencies: count again when the page shows another model
  useEffect(() => {
    if (deadEnd) track('model_no_gguf_deadend')
  }, [deadEnd, modelId])

  if (files.length === 0) {
    return (
      <div className="flex flex-col gap-2 rounded-lg border border-border bg-card p-5">
        <h2 className="text-lg font-semibold">Install on a machine</h2>
        <p className="text-sm leading-relaxed text-muted-foreground">
          rbee installs models in GGUF format. This repository doesn’t have GGUF files;{' '}
          <Link
            href={`/models/huggingface?search=${encodeURIComponent(`${modelName} gguf`)}`}
            className="text-amber-400 hover:text-amber-300"
          >
            look for a GGUF version
          </Link>
          .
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
    if (!chosen) return
    const controller = new AbortController()
    abortRef.current = controller
    setLog([])
    setPhase({ kind: 'downloading' })
    const family = modelFamily(modelId)
    track('model_download_start', family)
    try {
      const outcome = await downloadModel(chosen.url, `${modelId}:${file?.path}`, pushLog, controller.signal)
      if (outcome.end === 'done') track('model_download_done', family)
      else track('model_download_fail', outcome.end === 'cancelled' ? 'cancelled' : 'error')
      if (outcome.end === 'done') setPhase({ kind: 'downloaded' })
      else if (outcome.end === 'cancelled') setPhase({ kind: 'idle' })
      else setPhase({ kind: 'failed', message: outcome.message })
    } catch (error) {
      track('model_download_fail', 'error')
      setPhase({ kind: 'failed', message: error instanceof Error ? error.message : 'Download failed.' })
    }
  }

  const start = async () => {
    if (!chosen) return
    const devices = status[chosen.id]?.devices ?? []
    const worker = workerBackendFor(devices)?.worker ?? 'auto'
    setPhase({ kind: 'starting' })
    track('worker_spawn_start', worker)
    try {
      const outcome = await spawnWorker(chosen.url, `${modelId}:${file?.path}`, devices, pushLog)
      if (outcome.end === 'done') track('worker_spawn_done', worker)
      else track('worker_spawn_fail', 'error')
      setPhase(
        outcome.end === 'done'
          ? { kind: 'started' }
          : { kind: 'failed', message: outcome.end === 'failed' ? outcome.message : 'Cancelled.' },
      )
    } catch (error) {
      track('worker_spawn_fail', 'error')
      setPhase({ kind: 'failed', message: error instanceof Error ? error.message : 'Could not start the model.' })
    }
  }

  const busy = phase.kind === 'downloading' || phase.kind === 'starting'

  return (
    <div className="flex flex-col gap-5 rounded-lg border border-border bg-card p-5">
      <div className="flex flex-wrap items-baseline justify-between gap-2">
        <h2 className="text-lg font-semibold">Install on a machine</h2>
        {smallest && (
          <span className="text-sm text-muted-foreground">
            {files.length} {files.length === 1 ? 'version' : 'versions'}, from {formatGb(smallest.size)}
          </span>
        )}
      </div>

      {unpaired.length > 0 && (
        <p className="text-sm text-muted-foreground">
          {unpaired.map((m) => m.name).join(', ')} {unpaired.length === 1 ? 'needs' : 'need'} pairing first.{' '}
          <Link href="/machines" className="text-amber-400 hover:text-amber-300">
            Pair on My machines
          </Link>
        </p>
      )}

      {online.length === 0 ? (
        unpaired.length === 0 && (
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
              const mem = usableMemoryGb(status[m.id]?.devices ?? [])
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
            {files.map((f) => (
              <option key={f.path} value={f.path}>
                {f.quant ?? f.path} · {formatGb(f.size)} · needs ≈{memoryForGb(f)} GB
              </option>
            ))}
          </select>
          {chosenMemory !== undefined && memoryForGb(file) > chosenMemory && (
            <span className="text-red-300">Too big for {chosen?.name}</span>
          )}
        </label>
      )}

      {online.length > 0 && (
        <div className="flex flex-wrap items-center gap-3">
          {(phase.kind === 'idle' || phase.kind === 'failed') && (
            <button
              type="button"
              onClick={install}
              className="min-h-12 rounded bg-primary px-5 font-semibold text-primary-foreground hover:bg-amber-400"
            >
              Install on {chosen?.name}
            </button>
          )}
          {phase.kind === 'downloading' && (
            <>
              <span className="text-amber-300">Downloading to {chosen?.name}…</span>
              <button
                type="button"
                onClick={() => abortRef.current?.abort()}
                className="min-h-11 rounded border border-[#33425c] px-4 text-red-300 hover:border-red-300"
              >
                Cancel
              </button>
            </>
          )}
          {phase.kind === 'downloaded' && (
            <>
              <span className="text-emerald-300">Downloaded to {chosen?.name}.</span>
              <button
                type="button"
                onClick={start}
                className="min-h-12 rounded bg-primary px-5 font-semibold text-primary-foreground hover:bg-amber-400"
              >
                Start it
              </button>
            </>
          )}
          {phase.kind === 'starting' && <span className="text-amber-300">Starting on {chosen?.name}…</span>}
          {phase.kind === 'started' && (
            <span className="text-emerald-300">
              Running on {chosen?.name}.{' '}
              <Link href="/machines" className="text-amber-400 hover:text-amber-300">
                See My machines
              </Link>
            </span>
          )}
        </div>
      )}

      {phase.kind === 'failed' && (
        <p role="alert" className="rounded border border-[#5c2a2a] bg-[#2a1414] px-4 py-3 text-sm text-red-200">
          {phase.message}
        </p>
      )}

      {log.length > 0 && (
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

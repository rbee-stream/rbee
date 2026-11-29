'use client'

import Link from 'next/link'
import { useState } from 'react'
import { checkHealth, DEFAULT_HIVE_URL, getDevices, type HiveDevice, normalizeHiveUrl } from '@/lib/hive'
import { addMachine } from '@/lib/useMachines'

type Os = 'linux' | 'mac' | 'windows'
type Step = 'install' | 'found' | 'done'

const OS_TABS: { id: Os; label: string }[] = [
  { id: 'linux', label: 'Linux' },
  { id: 'mac', label: 'macOS' },
  { id: 'windows', label: 'Windows' },
]

const INSTALL_COMMAND = 'curl -fsSL https://rbee.stream/install | sh'

function StepCard({
  n,
  title,
  state,
  children,
}: {
  n: number
  title: string
  state: 'active' | 'done' | 'todo'
  children: React.ReactNode
}) {
  return (
    <section
      className={`flex flex-col gap-4 rounded-lg border bg-card p-6 ${state === 'active' ? 'border-primary' : 'border-border'} ${
        state === 'todo' ? 'opacity-60' : ''
      }`}
    >
      <div className="flex items-center gap-3.5">
        <span
          className={`flex size-[30px] shrink-0 items-center justify-center rounded-full font-mono text-sm ${
            state === 'done'
              ? 'bg-emerald-500 text-[#0b1220]'
              : state === 'active'
                ? 'bg-primary text-primary-foreground'
                : 'border border-input text-muted-foreground'
          }`}
        >
          {n}
        </span>
        <h2 className="text-[19px] font-semibold">{title}</h2>
      </div>
      {children}
    </section>
  )
}

export function ConnectFlow() {
  const [os, setOs] = useState<Os>('linux')
  const [step, setStep] = useState<Step>('install')
  const [checking, setChecking] = useState(false)
  const [notFound, setNotFound] = useState(false)
  const [remoteOpen, setRemoteOpen] = useState(false)
  const [address, setAddress] = useState('')
  const [url, setUrl] = useState(DEFAULT_HIVE_URL)
  const [name, setName] = useState('')
  const [devices, setDevices] = useState<HiveDevice[]>([])
  const [copied, setCopied] = useState(false)

  const lookFor = async (candidate: string) => {
    setChecking(true)
    setNotFound(false)
    const target = normalizeHiveUrl(candidate)
    const ok = await checkHealth(target)
    if (ok) {
      setUrl(target)
      try {
        setDevices(await getDevices(target))
      } catch {
        setDevices([])
      }
      const host = new URL(target).hostname
      setName(host === 'localhost' || host === '127.0.0.1' ? 'this-computer' : host)
      setStep('found')
    } else {
      setNotFound(true)
    }
    setChecking(false)
  }

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(INSTALL_COMMAND)
      setCopied(true)
      setTimeout(() => setCopied(false), 1500)
    } catch {
      setCopied(false)
    }
  }

  const gpus = devices.filter((d) => d.device_type === 'gpu')
  const hardware =
    gpus.length > 0
      ? gpus.map((g) => `${g.name}${g.vram_gb ? ` with ${g.vram_gb} GB` : ''}`).join(', ')
      : 'no GPU found, so models run on the CPU'

  return (
    <div className="flex flex-col gap-5">
      <StepCard n={1} title="Install rbee" state={step === 'install' ? 'active' : 'done'}>
        <div role="tablist" aria-label="Operating system" className="flex flex-wrap gap-1.5">
          {OS_TABS.map((t) => (
            <button
              key={t.id}
              type="button"
              role="tab"
              aria-selected={os === t.id}
              onClick={() => setOs(t.id)}
              className={`h-10 rounded border px-4 text-sm ${
                os === t.id
                  ? 'border-primary bg-[#2d2410] text-amber-300'
                  : 'border-[#33425c] text-[#cdd5e1] hover:border-input'
              }`}
            >
              {t.label}
            </button>
          ))}
        </div>
        {os === 'windows' ? (
          <p className="leading-relaxed text-muted-foreground">
            Windows support is on the way. Until then, install rbee inside WSL 2 with the Linux command; your NVIDIA GPU
            works there too.
          </p>
        ) : (
          <div className="flex flex-col gap-2.5">
            <p className="text-muted-foreground">Paste this into a terminal on that machine:</p>
            <div className="flex items-stretch overflow-hidden rounded border border-border bg-[#0a111e]">
              <code className="flex-1 overflow-x-auto whitespace-nowrap px-4 py-3.5 font-mono text-sm">
                {INSTALL_COMMAND}
              </code>
              <button
                type="button"
                onClick={copy}
                aria-label="Copy install command"
                className="min-w-[72px] border-l border-border bg-card px-4 text-sm hover:text-amber-400"
              >
                {copied ? 'Copied' : 'Copy'}
              </button>
            </div>
            <span className="text-[13px] text-[#8794a8]">
              {os === 'mac'
                ? 'Works on Apple Silicon and Intel Macs.'
                : 'Detects NVIDIA GPUs, and falls back to the CPU.'}
            </span>
          </div>
        )}
        {step === 'install' && (
          <div className="flex flex-col gap-3">
            <div className="flex flex-wrap gap-2.5">
              <button
                type="button"
                onClick={() => lookFor(DEFAULT_HIVE_URL)}
                disabled={checking}
                className="min-h-11 rounded bg-primary px-4.5 font-semibold text-primary-foreground hover:bg-amber-400 disabled:opacity-60"
              >
                {checking ? 'Looking…' : 'Find rbee on this computer'}
              </button>
              <button
                type="button"
                onClick={() => setRemoteOpen((v) => !v)}
                aria-expanded={remoteOpen}
                className="min-h-11 rounded border border-input px-4.5 hover:border-amber-400"
              >
                It’s another computer
              </button>
            </div>
            {remoteOpen && (
              <form
                onSubmit={(e) => {
                  e.preventDefault()
                  if (address.trim()) void lookFor(address)
                }}
                className="flex flex-wrap items-end gap-2.5"
              >
                <label className="flex flex-col gap-2 text-[15px]">
                  Its address on your network
                  <input
                    value={address}
                    onChange={(e) => setAddress(e.target.value)}
                    placeholder="192.168.1.40"
                    className="h-11 w-64 rounded border border-input bg-[#0a111e] px-3.5 font-mono text-[15px] outline-amber-500 placeholder:text-[#66738a]"
                  />
                </label>
                <button
                  type="submit"
                  disabled={checking}
                  className="h-11 rounded border border-input px-4 hover:border-amber-400 disabled:opacity-60"
                >
                  Connect
                </button>
              </form>
            )}
            {notFound && (
              <div
                role="alert"
                className="flex flex-col gap-2 rounded border border-[#5c2a2a] bg-[#2a1414] p-4 text-sm leading-relaxed"
              >
                <span className="font-medium text-red-200">Couldn’t reach rbee.</span>
                <ul className="list-disc space-y-1 pl-5 text-[#e8c4c4]">
                  <li>
                    Your browser must let rbee.stream reach apps on this device. Chrome and Edge ask once: choose{' '}
                    <strong>Allow</strong>. If you blocked it, click the icon left of the address bar, allow local
                    network access, and try again.
                  </li>
                  <li>
                    Check that the service is running: <code className="font-mono">rbee-hive</code> should be listening
                    on port 7835.
                  </li>
                  <li>For another computer, its firewall must allow port 7835.</li>
                </ul>
              </div>
            )}
          </div>
        )}
      </StepCard>

      <StepCard n={2} title="Name it" state={step === 'found' ? 'active' : step === 'done' ? 'done' : 'todo'}>
        {step === 'found' ? (
          <form
            onSubmit={(e) => {
              e.preventDefault()
              addMachine(name.trim() || 'my-machine', url)
              setStep('done')
            }}
            className="flex flex-col gap-4"
          >
            <span className="flex items-center gap-2.5 text-emerald-300">
              <span aria-hidden="true" className="size-2 rounded-full bg-emerald-500" />
              Found rbee at {url.replace(/^https?:\/\//, '')}: {hardware}.
            </span>
            <label className="flex flex-col gap-2 text-[15px]">
              Name
              <input
                value={name}
                onChange={(e) => setName(e.target.value)}
                className="h-11 max-w-80 rounded border border-input bg-[#0a111e] px-3.5 font-mono text-[15px] outline-amber-500"
              />
            </label>
            <button
              type="submit"
              className="min-h-11 self-start rounded bg-primary px-4.5 font-semibold text-primary-foreground hover:bg-amber-400"
            >
              Save machine
            </button>
          </form>
        ) : (
          <p className="text-muted-foreground">
            {step === 'done' ? `Saved as ${name}.` : 'Once rbee answers, give the machine a name you’ll recognise.'}
          </p>
        )}
      </StepCard>

      <StepCard n={3} title="Pick your first model" state={step === 'done' ? 'active' : 'todo'}>
        {step === 'done' ? (
          <div className="flex flex-wrap gap-2.5">
            <Link
              href="/models"
              className="rounded bg-primary px-4.5 py-3 font-semibold text-primary-foreground hover:bg-amber-400"
            >
              Browse models that fit
            </Link>
            <Link href="/machines" className="rounded border border-input px-4.5 py-3 hover:border-amber-400">
              Go to My machines
            </Link>
          </div>
        ) : (
          <p className="text-muted-foreground">We’ll show which models fit the GPU we find.</p>
        )}
      </StepCard>
    </div>
  )
}

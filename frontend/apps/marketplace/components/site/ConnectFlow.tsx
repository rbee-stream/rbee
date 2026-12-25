'use client'

import {
  checkHealth,
  DEFAULT_HIVE_URL,
  getDevices,
  HIVE_PORT,
  type HiveDevice,
  HivePairingError,
  needsPairing,
  normalizeHiveUrl,
  OtherVersionError,
  pairHive,
} from '@rbee/client'
import Link from 'next/link'
import { useState } from 'react'
import { pairFailReason, track, trackInstallSelectionCopy, unreachableReason } from '@/lib/analytics'
import { DOCS_URL, INSTALL_COMMAND } from '@/lib/constants'
import { addMachine } from '@/lib/useMachines'
import { PairCodeCommand } from './PairForm'

type Os = 'linux' | 'mac' | 'windows'
type Step = 'install' | 'found' | 'done'

const OS_TABS: { id: Os; label: string }[] = [
  { id: 'linux', label: 'Linux' },
  { id: 'mac', label: 'macOS' },
  { id: 'windows', label: 'Windows' },
]

const CONNECT_COMMAND = `${INSTALL_COMMAND} && ~/.local/bin/rbee hive start`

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
          data-md="skip"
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
        <h2 className="text-[19px] font-semibold">
          <span hidden data-md="only">
            {n}.{' '}
          </span>
          {title}
        </h2>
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
  const [badAddress, setBadAddress] = useState(false)
  const [remoteOpen, setRemoteOpen] = useState(false)
  const [address, setAddress] = useState('')
  const [url, setUrl] = useState(DEFAULT_HIVE_URL)
  const [name, setName] = useState('')
  const [devices, setDevices] = useState<HiveDevice[]>([])
  const [copied, setCopied] = useState(false)
  // Not when this browser is already paired with the machine
  const [needsCode, setNeedsCode] = useState(true)
  const [code, setCode] = useState('')
  const [saving, setSaving] = useState(false)
  const [saveError, setSaveError] = useState<string | null>(null)
  const [blocked, setBlocked] = useState(false)
  const [otherVersion, setOtherVersion] = useState<string | null>(null)

  const lookFor = async (candidate: string) => {
    setNotFound(false)
    setBlocked(false)
    setOtherVersion(null)
    setSaveError(null)
    const target = normalizeHiveUrl(candidate)
    setBadAddress(target === null)
    if (target === null) return
    setChecking(true)
    // One attempt ends in at most one of machine_paired and machine_pair_fail.
    track('machine_pair_attempt')
    const ok = await checkHealth(target)
    if (ok) {
      setUrl(target)
      try {
        setDevices(await getDevices(target))
        setNeedsCode(false)
      } catch (error) {
        setDevices([])
        setNeedsCode(true)
        const refused = error instanceof HivePairingError && !needsPairing(error)
        if (refused || error instanceof OtherVersionError) {
          track('machine_pair_fail', 'error')
          setBlocked(refused)
          if (!refused) setOtherVersion(error.message)
          setChecking(false)
          return
        }
      }
      const host = new URL(target).hostname
      setName(host === 'localhost' || host === '127.0.0.1' ? 'this-computer' : host)
      setStep('found')
    } else {
      track('machine_pair_fail', unreachableReason(target))
      setNotFound(true)
    }
    setChecking(false)
  }

  const save = async () => {
    // Finding the machine counted the first attempt; a retry after a failure is another one.
    if (saveError) track('machine_pair_attempt')
    setSaving(true)
    setSaveError(null)
    try {
      if (needsCode) {
        await pairHive(url, code)
        try {
          setDevices(await getDevices(url))
        } catch {
          setDevices([])
        }
      }
      addMachine(name.trim() || 'my-machine', url)
      track('machine_paired')
      setStep('done')
    } catch (error) {
      track('machine_pair_fail', pairFailReason(error, url))
      setSaveError(error instanceof Error ? error.message : 'Pairing failed.')
    }
    setSaving(false)
  }

  const copy = async () => {
    try {
      await navigator.clipboard.writeText(CONNECT_COMMAND)
      track('install_cmd_copy')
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
      <StepCard n={1} title="Install rbee stream" state={step === 'install' ? 'active' : 'done'}>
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
            Windows support is on the way. Until then, install rbee stream inside WSL 2 with the Linux command; your
            NVIDIA GPU works there too.
          </p>
        ) : (
          <div className="flex flex-col gap-2.5">
            <p className="text-muted-foreground">Paste this into a terminal on that machine:</p>
            <div className="flex items-stretch overflow-hidden rounded border border-border bg-[#0a111e]">
              <code
                onCopy={trackInstallSelectionCopy}
                className="flex-1 overflow-x-auto whitespace-nowrap px-4 py-3.5 font-mono text-sm"
              >
                {CONNECT_COMMAND}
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
              This installs rbee stream and starts its hive. The{' '}
              <a href={DOCS_URL} className="text-amber-400 hover:text-amber-300">
                installation guide
              </a>{' '}
              covers GPU backends and starting it at boot.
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
                {checking ? 'Looking…' : 'Find rbee stream on this computer'}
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
            {badAddress && (
              <p
                role="alert"
                className="rounded border border-[#5c2a2a] bg-[#2a1414] p-4 text-sm leading-relaxed text-red-200"
              >
                That isn’t an address. Enter a name or number like <code className="font-mono">192.168.1.40</code>.
              </p>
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
                    Check on that machine that the hive runs: <code className="font-mono">rbee hive status</code>.
                  </li>
                  <li>For another computer, its firewall must allow port {HIVE_PORT}.</li>
                </ul>
              </div>
            )}
            {otherVersion && (
              <p
                role="alert"
                className="rounded border border-[#5c2a2a] bg-[#2a1414] p-4 text-sm leading-relaxed text-red-200"
              >
                {otherVersion}
              </p>
            )}
            {blocked && (
              <p
                role="alert"
                className="rounded border border-[#5c2a2a] bg-[#2a1414] p-4 text-sm leading-relaxed text-red-200"
              >
                rbee stream is running there, but it doesn’t accept requests from this website. Add this site’s address
                to <code className="font-mono">RBEE_ALLOWED_ORIGINS</code> of the rbee-hive there, start it again and
                try once more.
              </p>
            )}
          </div>
        )}
      </StepCard>

      <StepCard
        n={2}
        title={needsCode ? 'Pair and name it' : 'Name it'}
        state={step === 'found' ? 'active' : step === 'done' ? 'done' : 'todo'}
      >
        {step === 'found' ? (
          <form
            onSubmit={(e) => {
              e.preventDefault()
              void save()
            }}
            className="flex flex-col gap-4"
          >
            <span className="flex items-center gap-2.5 text-emerald-300">
              <span aria-hidden="true" className="size-2 rounded-full bg-emerald-500" />
              {needsCode
                ? `Found rbee stream at ${url.replace(/^https?:\/\//, '')}.`
                : `Found rbee stream at ${url.replace(/^https?:\/\//, '')}: ${hardware}.`}
            </span>
            {needsCode && (
              <label className="flex flex-col gap-2 text-[15px]">
                Pairing code
                <span className="text-sm text-muted-foreground">
                  The command above printed it, like <code className="font-mono">JX6H-3KY4</code>. Lost it? On that
                  machine, <PairCodeCommand />
                </span>
                <input
                  value={code}
                  onChange={(e) => setCode(e.target.value)}
                  required
                  autoComplete="off"
                  spellCheck={false}
                  placeholder="XXXX-XXXX"
                  className="h-12 max-w-56 rounded border border-input bg-[#0a111e] px-3.5 font-mono text-xl uppercase tracking-[0.15em] outline-amber-500 placeholder:text-[#66738a]"
                />
              </label>
            )}
            <label className="flex flex-col gap-2 text-[15px]">
              Name
              <input
                value={name}
                onChange={(e) => setName(e.target.value)}
                className="h-11 max-w-80 rounded border border-input bg-[#0a111e] px-3.5 font-mono text-[15px] outline-amber-500"
              />
            </label>
            {saveError && (
              <p role="alert" className="rounded border border-[#5c2a2a] bg-[#2a1414] px-4 py-3 text-sm text-red-200">
                {saveError}
              </p>
            )}
            <button
              type="submit"
              disabled={saving}
              className="min-h-11 self-start rounded bg-primary px-4.5 font-semibold text-primary-foreground hover:bg-amber-400 disabled:opacity-60"
            >
              {saving ? 'Pairing…' : needsCode ? 'Pair and save' : 'Save machine'}
            </button>
          </form>
        ) : (
          <p className="text-muted-foreground">
            {step === 'done'
              ? `Saved as ${name}.`
              : 'Once rbee stream answers, give the machine a name you’ll recognise.'}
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

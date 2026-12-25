'use client'

// Enter the one-time code a machine's rbee-hive printed, so this browser may control it.
import { isLoopback, pairHive } from '@rbee/client'
import { useState } from 'react'
import { pairFailReason, track } from '@/lib/analytics'

/**
 * Pair this browser with a hive, and count how the attempt ends: once, as machine_paired or machine_pair_fail. Without
 * a code the browser is paired already. `counted`: the start of the attempt was counted when the machine was found.
 */
export async function pairMachine(hiveUrl: string, code: string | null, counted = false): Promise<void> {
  if (!counted) track('machine_pair_attempt')
  try {
    if (code !== null) await pairHive(hiveUrl, code)
    track('machine_paired')
  } catch (error) {
    track('machine_pair_fail', pairFailReason(error, hiveUrl))
    throw error
  }
}

export function PairingCode({
  hiveUrl,
  value,
  onChange,
}: {
  hiveUrl: string
  value: string
  onChange: (code: string) => void
}) {
  return (
    <label className="flex flex-col gap-2 text-[15px]">
      Pairing code
      <span className="text-sm leading-relaxed text-muted-foreground">
        The machine printed it when its hive started, like <code className="font-mono">JX6H-3KY4</code>. Lost it? On{' '}
        {isLoopback(hiveUrl) ? 'this computer' : 'that machine'}, run{' '}
        <code className="font-mono text-foreground">rbee hive pair-code</code>.
      </span>
      <input
        value={value}
        onChange={(e) => onChange(e.target.value)}
        required
        autoComplete="off"
        spellCheck={false}
        placeholder="XXXX-XXXX"
        className="h-12 max-w-56 rounded border border-input bg-[#0a111e] px-3.5 font-mono text-xl uppercase tracking-[0.15em] outline-amber-500 placeholder:text-[#66738a]"
      />
    </label>
  )
}

/** What to do when a hive takes nothing from this website */
export function RefusedWebsite() {
  return (
    <>
      rbee stream is running there, but it doesn’t accept requests from this website. Add this site’s address to{' '}
      <code className="font-mono">RBEE_ALLOWED_ORIGINS</code> of the rbee-hive there, start it again and try once more.
    </>
  )
}

export function PairForm({
  hiveUrl,
  again,
  onPaired,
}: {
  hiveUrl: string
  /** The machine dropped the token of this browser. */
  again: boolean
  onPaired: () => void
}) {
  const [code, setCode] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)

  return (
    <form
      onSubmit={async (e) => {
        e.preventDefault()
        setBusy(true)
        setError(null)
        try {
          await pairMachine(hiveUrl, code)
          onPaired()
        } catch (err) {
          setError(err instanceof Error ? err.message : 'Pairing failed.')
        }
        setBusy(false)
      }}
      className="flex flex-col gap-3"
    >
      <p className="text-sm leading-relaxed text-muted-foreground">
        {again
          ? 'This machine no longer recognises this browser. Enter its pairing code to reconnect.'
          : 'Enter the pairing code of this machine to let this browser control it.'}
      </p>
      <PairingCode hiveUrl={hiveUrl} value={code} onChange={setCode} />
      <button
        type="submit"
        disabled={busy}
        className="h-11 self-start rounded bg-primary px-4 font-semibold text-primary-foreground hover:bg-amber-400 disabled:opacity-60"
      >
        {busy ? 'Pairing…' : 'Pair'}
      </button>
      {error && (
        <p role="alert" className="text-sm text-red-300">
          {error}
        </p>
      )}
    </form>
  )
}

'use client'

// Enter the one-time code a machine's rbee-hive printed, so this browser may control it.
import { pairHive } from '@rbee/client'
import { useState } from 'react'
import { pairFailReason, track } from '@/lib/analytics'

/** How to see the code again on the machine itself. */
export function PairCodeCommand() {
  return (
    <>
      run <code className="font-mono text-foreground">curl -s localhost:7835/v1/pair/code</code>. If rbee-hive has an{' '}
      <code className="font-mono text-foreground">RBEE_TOKEN</code> there, run{' '}
      <code className="font-mono text-foreground">
        curl -s -H "Authorization: Bearer $RBEE_TOKEN" localhost:7835/v1/pair/code
      </code>
      .
    </>
  )
}

export function PairForm({
  hiveUrl,
  reason,
  onPaired,
}: {
  hiveUrl: string
  /** Why pairing is needed: never paired, or the machine dropped this browser's token. */
  reason: 'pairing_required' | 'invalid_token'
  onPaired: () => void
}) {
  const [code, setCode] = useState('')
  const [busy, setBusy] = useState(false)
  const [error, setError] = useState<string | null>(null)
  const host = new URL(hiveUrl).hostname
  const local = host === 'localhost' || host === '127.0.0.1'

  return (
    <form
      onSubmit={async (e) => {
        e.preventDefault()
        setBusy(true)
        setError(null)
        track('machine_pair_attempt')
        try {
          await pairHive(hiveUrl, code)
          track('machine_paired')
          setCode('')
          onPaired()
        } catch (err) {
          track('machine_pair_fail', pairFailReason(err, hiveUrl))
          setError(err instanceof Error ? err.message : 'Pairing failed.')
        }
        setBusy(false)
      }}
      className="flex flex-col gap-3"
    >
      <p className="text-sm leading-relaxed text-muted-foreground">
        {reason === 'invalid_token'
          ? 'This machine no longer recognises this browser. Enter its pairing code to reconnect.'
          : 'Enter the pairing code this machine printed to let this browser control it.'}{' '}
        Lost it? On {local ? 'this computer' : 'that machine'}, <PairCodeCommand />
      </p>
      <div className="flex flex-wrap items-end gap-2.5">
        <label className="flex flex-col gap-1.5 text-sm">
          Pairing code
          <input
            value={code}
            onChange={(e) => setCode(e.target.value)}
            required
            autoComplete="off"
            spellCheck={false}
            placeholder="XXXX-XXXX"
            className="h-11 w-44 rounded border border-input bg-[#0a111e] px-3 font-mono text-lg uppercase tracking-[0.12em] outline-amber-500 placeholder:text-[#66738a]"
          />
        </label>
        <button
          type="submit"
          disabled={busy}
          className="h-11 rounded bg-primary px-4 font-semibold text-primary-foreground hover:bg-amber-400 disabled:opacity-60"
        >
          {busy ? 'Pairing…' : 'Pair'}
        </button>
      </div>
      {error && <p className="text-sm text-red-300">{error}</p>}
    </form>
  )
}

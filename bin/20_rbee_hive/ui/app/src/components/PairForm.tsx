import { pairHive } from '@rbee/client'
import { Button, Input, Label } from '@rbee/ui/atoms'
import { useState } from 'react'
import { HIVE_URL, useChange } from '../useHive'
import { ErrorText } from './Section'

/** Shown while the hive asks for a token. The page connects by itself after the pairing. */
export function PairForm() {
  const [code, setCode] = useState('')
  const pair = useChange(() => pairHive(HIVE_URL, code))
  return (
    <form
      className="max-w-md space-y-2"
      onSubmit={(event) => {
        event.preventDefault()
        pair.run()
      }}
    >
      <Label htmlFor="code">Pairing code</Label>
      <p className="text-sm text-muted-foreground">
        This hive asks for a token. Enter its pairing code. To see it, run{' '}
        <code className="font-mono text-foreground">rbee hive pair-code</code> on that machine.
      </p>
      <div className="flex gap-2">
        <Input
          id="code"
          value={code}
          onChange={(event) => setCode(event.target.value)}
          placeholder="XXXX-XXXX"
          autoComplete="off"
        />
        <Button type="submit" disabled={pair.pending || !code.trim()}>
          {pair.pending ? 'Pairing…' : 'Pair'}
        </Button>
      </div>
      <ErrorText error={pair.error} />
    </form>
  )
}

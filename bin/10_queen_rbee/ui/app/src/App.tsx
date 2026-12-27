import {
  LostConnectionError,
  type MachineStatus,
  needsPairing,
  type QueenSnapshot,
  signInToQueen,
  subscribe,
  workerStatus,
} from '@rbee/client'
import { Badge, Button, Card, CardContent, CardDescription, CardHeader, CardTitle, Input, Label } from '@rbee/ui/atoms'
import { type FormEvent, useEffect, useState } from 'react'

/** The queen serves this page. */
const QUEEN_URL = window.location.origin

/**
 * The last state the queen sent (null before the first), whether it answers (null until that is known), and what keeps
 * this page from it: the queen asks for its key, or answers with an error.
 */
function useQueenState() {
  const [snapshot, setSnapshot] = useState<QueenSnapshot | null>(null)
  const [connected, setConnected] = useState<boolean | null>(null)
  const [error, setError] = useState<Error>()
  useEffect(
    () =>
      subscribe<QueenSnapshot>(QUEEN_URL, setSnapshot, (now, error) => {
        setConnected(now)
        setError(error)
      }),
    [],
  )
  return {
    snapshot,
    connected,
    locked: needsPairing(error),
    refusal: error instanceof LostConnectionError ? undefined : error?.message,
  }
}

export default function App() {
  const { snapshot, connected, locked, refusal } = useQueenState()
  const machines = locked ? undefined : snapshot?.machines
  return (
    <div className="min-h-screen bg-background text-foreground font-sans p-6 space-y-6">
      <div className="flex items-center gap-4">
        <h1 className="text-3xl font-bold">Queen</h1>
        <Badge variant={connected === false ? 'destructive' : connected ? 'default' : 'secondary'}>
          {connected === false ? 'Disconnected' : connected ? 'Connected' : 'Connecting…'}
        </Badge>
      </div>
      {locked && <KeyForm />}
      {connected === false && !locked && (
        <p role="alert" className="text-sm text-destructive">
          {refusal ??
            (machines
              ? 'Lost the connection to the queen. This is what it sent last. Trying again…'
              : 'The queen does not answer. Trying again…')}
        </p>
      )}
      {machines?.length === 0 && <p className="text-muted-foreground">No machine is on the list of this queen.</p>}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-6 items-start">
        {machines?.map((machine) => (
          <MachineCard key={machine.name} machine={machine} />
        ))}
      </div>
    </div>
  )
}

/** Shown while the queen asks for its key. The page connects by itself once it has it. */
function KeyForm() {
  const [key, setKey] = useState('')
  const [pending, setPending] = useState(false)
  const [error, setError] = useState('')
  const submit = async (event: FormEvent) => {
    event.preventDefault()
    setPending(true)
    setError('')
    await signInToQueen(QUEEN_URL, key.trim()).catch((error: Error) => setError(error.message))
    setPending(false)
  }
  return (
    <form className="max-w-md space-y-2" onSubmit={submit}>
      <Label htmlFor="key">Key of the queen</Label>
      <p className="text-sm text-muted-foreground">
        This queen asks for its key: the RBEE_API_KEY it was started with.
      </p>
      <div className="flex gap-2">
        <Input
          id="key"
          type="password"
          value={key}
          onChange={(event) => setKey(event.target.value)}
          autoComplete="current-password"
        />
        <Button type="submit" disabled={pending || !key.trim()}>
          Connect
        </Button>
      </div>
      {error && (
        <p role="alert" className="text-sm text-destructive">
          {error}
        </p>
      )}
    </form>
  )
}

const SOURCES: Record<MachineStatus['source'], string> = {
  file: 'added with rbee hive add',
  environment: 'from RBEE_HIVES',
  local: 'this machine',
}

function MachineCard({ machine }: { machine: MachineStatus }) {
  const { name, url, source, state } = machine
  const workers = state === 'online' ? machine.snapshot.workers : []
  return (
    <Card role="region" aria-label={name}>
      <CardHeader>
        <CardTitle className="flex items-center gap-2">
          {name}
          <Badge variant={state === 'online' ? 'default' : state === 'offline' ? 'destructive' : 'secondary'}>
            {state}
          </Badge>
        </CardTitle>
        <CardDescription>{[url, SOURCES[source]].filter(Boolean).join(' · ')}</CardDescription>
        {state === 'offline' && <p className="text-sm text-destructive">{machine.reason}</p>}
        {state === 'online' && (
          <p className="text-sm text-muted-foreground">
            {workers.length === 1 ? '1 worker' : `${workers.length} workers`} · version {machine.version}
          </p>
        )}
      </CardHeader>
      {workers.length > 0 && (
        <CardContent>
          <ul className="divide-y divide-border rounded-md border border-border">
            {workers.map((worker) => (
              <li key={worker.id} className="p-3">
                <div className="truncate text-sm font-medium">{worker.model}</div>
                <div className="text-xs text-muted-foreground">
                  {worker.id} · {workerStatus(worker)}
                </div>
              </li>
            ))}
          </ul>
        </CardContent>
      )}
    </Card>
  )
}

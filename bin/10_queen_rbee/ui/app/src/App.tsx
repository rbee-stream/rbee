import { type MachineState, type Snapshot, subscribe } from '@rbee/client'
import { Badge, Card, CardContent, CardDescription, CardHeader, CardTitle } from '@rbee/ui/atoms'
import { useEffect, useState } from 'react'

/** The last state the queen sent (null before the first), and whether it answers (null until that is known). */
function useQueenState() {
  const [snapshot, setSnapshot] = useState<Snapshot | null>(null)
  const [connected, setConnected] = useState<boolean | null>(null)
  // The queen serves this page.
  useEffect(() => subscribe(window.location.origin, setSnapshot, setConnected), [])
  return { snapshot, connected }
}

export default function App() {
  const { snapshot, connected } = useQueenState()
  const machines = snapshot?.machines
  return (
    <div className="min-h-screen bg-background text-foreground font-sans p-6 space-y-6">
      <div className="flex items-center gap-4">
        <h1 className="text-3xl font-bold">Queen</h1>
        <Badge variant={connected === false ? 'destructive' : connected ? 'default' : 'secondary'}>
          {connected === false ? 'Disconnected' : connected ? 'Connected' : 'Connecting…'}
        </Badge>
      </div>
      {connected === false && (
        <p role="alert" className="text-sm text-destructive">
          {machines
            ? 'Lost the connection to the queen. This is what it sent last. Trying again…'
            : 'The queen does not answer. Trying again…'}
        </p>
      )}
      {machines?.length === 0 && <p className="text-muted-foreground">No machine is connected to this queen.</p>}
      <div className="grid grid-cols-1 lg:grid-cols-2 gap-6 items-start">
        {machines?.map((machine) => (
          <Machine key={machine.id} machine={machine} />
        ))}
      </div>
    </div>
  )
}

function Machine({ machine: { id, workers } }: { machine: MachineState }) {
  return (
    <Card role="region" aria-label={id}>
      <CardHeader>
        <CardTitle>{id}</CardTitle>
        <CardDescription>{workers.length === 1 ? '1 worker' : `${workers.length} workers`}</CardDescription>
      </CardHeader>
      {workers.length > 0 && (
        <CardContent>
          <ul className="divide-y divide-border rounded-md border border-border">
            {workers.map((worker) => (
              <li key={worker.pid} className="p-3">
                <div className="truncate text-sm font-medium">{worker.model ?? 'Unknown model'}</div>
                <div className="text-xs text-muted-foreground">
                  port {worker.instance} · process {worker.pid}
                </div>
              </li>
            ))}
          </ul>
        </CardContent>
      )}
    </Card>
  )
}

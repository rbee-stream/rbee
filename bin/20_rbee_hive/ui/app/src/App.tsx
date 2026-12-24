import { Badge } from '@rbee/ui/atoms'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { useState } from 'react'
import { Models } from './components/Models'
import { PairForm } from './components/PairForm'
import { Row, Section } from './components/Section'
import { InstalledWorkers, Workers } from './components/Workers'
import { useConnection, useDevices } from './useHive'

export default function App() {
  const [client] = useState(
    () =>
      new QueryClient({
        defaultOptions: {
          // 'always': the hive is on this machine or network, also when there is no internet.
          queries: { retry: 1, networkMode: 'always', refetchOnWindowFocus: false },
          mutations: { networkMode: 'always' },
        },
      }),
  )
  return (
    <QueryClientProvider client={client}>
      <HivePage />
    </QueryClientProvider>
  )
}

function HivePage() {
  const { name, connected, unpaired } = useConnection()
  return (
    <div className="min-h-screen bg-background text-foreground font-sans p-6 space-y-6">
      <div className="flex items-center gap-4">
        <h1 className="text-3xl font-bold">{name ? `Hive: ${name}` : 'Hive'}</h1>
        <Badge variant={connected === false ? 'destructive' : connected ? 'default' : 'secondary'}>
          {connected === false ? 'Disconnected' : connected ? 'Connected' : 'Connecting…'}
        </Badge>
      </div>
      {connected === false && !unpaired && (
        <p role="alert" className="text-sm text-destructive">
          Lost the connection to this hive. What you see may be old. Trying again…
        </p>
      )}
      {unpaired ? (
        <PairForm />
      ) : (
        <div className="grid grid-cols-1 lg:grid-cols-2 gap-6 items-start">
          <Models />
          <Workers />
          <Devices />
          <InstalledWorkers />
        </div>
      )}
    </div>
  )
}

function Devices() {
  return (
    <Section
      title="Devices"
      description="What workers can run on"
      list={useDevices()}
      empty="No devices found."
      row={(device) => (
        <Row
          key={device.id}
          title={device.name}
          detail={[
            device.id,
            device.vram_gb && `${device.vram_gb} GB ${device.device_type === 'gpu' ? 'GPU memory' : 'memory'}`,
          ]
            .filter(Boolean)
            .join(' · ')}
        />
      )}
    />
  )
}

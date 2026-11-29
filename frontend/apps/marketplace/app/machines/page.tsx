import type { Metadata } from 'next'
import { MachinesDashboard } from '@/components/site/MachinesDashboard'

export const metadata: Metadata = {
  title: 'My machines',
  description: 'The machines you have connected to rbee, live from each one.',
}

export default function MachinesPage() {
  return <MachinesDashboard />
}

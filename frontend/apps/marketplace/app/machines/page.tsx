import type { Metadata } from 'next'
import { MachinesDashboard } from '@/components/site/MachinesDashboard'
import { pageMetadata } from '@/lib/seo'

// Lists machines saved in this browser only, so there is nothing here for search engines.
export const metadata: Metadata = pageMetadata({
  title: 'My machines',
  description: 'The machines you have connected to rbee stream, live from each one.',
  path: '/machines',
  noindex: true,
})

export default function MachinesPage() {
  return <MachinesDashboard />
}

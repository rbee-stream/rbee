// The queen, the hives, and the way to install another hive

import { PageContainer } from '@rbee/ui/molecules'
import { hive, queen, useMachines } from '@/services/services'
import { InstallHiveCard } from '../components/cards/InstallHiveCard'
import { ServiceCard } from '../components/cards/ServiceCard'
import { ErrorAlert } from '../components/ErrorAlert'

export default function ServicesPage() {
  // Each card asks for its own status, so a slow machine holds up no other.
  const { data: machines = [], error } = useMachines()
  return (
    <PageContainer
      title="Services"
      description="Manage Queen and Hive services"
      padding="default"
      helperText={[
        {
          title: 'Queen',
          description:
            'Knows all hives and their workers, and sends each request to a hive with a worker for its model. Its API works with every OpenAI client.',
        },
        {
          title: 'Hive',
          description:
            'Downloads models and starts and stops workers. Each machine that runs models has its own. Start localhost for the GPU and CPU of this machine, or install a hive on another machine over ssh.',
        },
      ]}
    >
      {error && <ErrorAlert error={error} />}
      <div className="flex flex-wrap gap-6 justify-center">
        <ServiceCard service={queen} description="Sends each request to a worker for its model" />
        {machines.map(({ name, url }) => (
          <ServiceCard key={name} service={hive(name)} description={url ?? 'This machine'} />
        ))}
        <InstallHiveCard />
      </div>
    </PageContainer>
  )
}

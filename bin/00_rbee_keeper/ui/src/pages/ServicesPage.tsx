// The queen, the hives, and the way to install another hive

import { PageContainer } from '@rbee/ui/molecules'
import { InstallHiveCard } from '@/components/cards/InstallHiveCard'
import { InstalledHiveList } from '@/components/InstalledHiveList'
import { QueenCard } from '../components/cards/QueenCard'

export default function KeeperPage() {
  return (
    <PageContainer
      title="Services"
      description="Manage Queen and Hive services"
      padding="default"
      helperText={[
        {
          title: 'Queen',
          description:
            'The orchestrator brain. Knows all hives and their workers, and sends each request to a hive with a worker for its model. Provides unified API and OpenAI compatibility. Start Queen first to enable orchestration.',
        },
        {
          title: 'Hive',
          description:
            'Manages worker lifecycle (spawn/stop workers) and model downloads. Each hive runs on a machine with GPUs/CPUs. Queen sends jobs to hives to provision workers, and sends it the requests for them. Start localhost hive for local GPU/CPU, or connect to remote hives via their URLs.',
        },
      ]}
    >
      <div className="flex flex-wrap gap-6 justify-center">
        <QueenCard />
        <InstalledHiveList />
        <InstallHiveCard />
      </div>
    </PageContainer>
  )
}

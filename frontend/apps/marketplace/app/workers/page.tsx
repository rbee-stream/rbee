import type { Metadata } from 'next'
import { WorkerListCard } from '@/components/workers/WorkerListCard'
import { WORKERS_PAGE } from '@/lib/pages'
import { pageMetadata } from '@/lib/seo'
import { WORKERS } from '@/lib/workers'

export const metadata: Metadata = pageMetadata(WORKERS_PAGE)

export default function WorkersPage() {
  return (
    <div className="container mx-auto py-8">
      <div className="space-y-2 mb-8">
        <h1 className="text-2xl font-semibold tracking-tight text-card-foreground md:text-3xl">AI Workers</h1>
        <p className="text-xs text-muted-foreground">The programs that run models on your machines</p>
      </div>
      <div className="grid grid-cols-1 md:grid-cols-2 lg:grid-cols-4 gap-4">
        {WORKERS.map((worker) => (
          <WorkerListCard key={worker.id} worker={worker} />
        ))}
      </div>
    </div>
  )
}

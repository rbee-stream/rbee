import type { Metadata } from 'next'
import { notFound } from 'next/navigation'
import { WorkerDetail } from '@/components/workers/WorkerDetail'
import { notFoundMetadata, pageMetadata, snippet } from '@/lib/seo'
import { workerById } from '@/lib/workers'

interface Props {
  params: Promise<{ slug: string }>
}

export async function generateMetadata({ params }: Props): Promise<Metadata> {
  const worker = workerById((await params).slug)
  if (!worker) return notFoundMetadata('Worker not found')
  return pageMetadata({
    title: worker.name,
    description: snippet(worker.description),
    path: `/workers/${worker.id}`,
    image: 'workers',
  })
}

export default async function WorkerDetailPage({ params }: Props) {
  const worker = workerById((await params).slug)
  if (!worker) notFound()
  return (
    <div className="container mx-auto px-4 py-8 max-w-7xl">
      <WorkerDetail worker={worker} />
    </div>
  )
}

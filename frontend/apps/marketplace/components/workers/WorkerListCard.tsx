import { Badge } from '@rbee/ui/atoms/Badge'
import { cn } from '@rbee/ui/utils'
import Image from 'next/image'
import Link from 'next/link'
import { BACKENDS, type SiteWorker } from '@/lib/workers'

export function WorkerListCard({ worker }: { worker: SiteWorker }) {
  return (
    <Link href={`/workers/${worker.id}`} className="block">
      <div className="border border-border rounded-lg overflow-hidden hover:border-primary/50 transition-colors bg-card h-full flex flex-col cursor-pointer">
        <div className="relative w-full aspect-square bg-muted">
          <Image
            src={worker.image}
            alt={worker.name}
            fill
            className="object-cover"
            sizes="(max-width: 768px) 100vw, (max-width: 1200px) 33vw, 25vw"
          />
        </div>
        <div className="p-4 flex-grow flex flex-col">
          <h3 className="font-bold text-lg truncate mb-2">{worker.name}</h3>
          <div className="flex flex-wrap gap-1 mb-2">
            {worker.builds.map(({ backend }) => (
              <Badge key={backend} variant="outline" className={cn('text-xs', BACKENDS[backend].color)}>
                {BACKENDS[backend].label}
              </Badge>
            ))}
          </div>
          <p className="text-sm text-muted-foreground line-clamp-2 mt-auto">{worker.description}</p>
        </div>
      </div>
    </Link>
  )
}

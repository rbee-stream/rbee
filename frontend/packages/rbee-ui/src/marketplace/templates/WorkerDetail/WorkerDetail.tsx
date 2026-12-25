'use client'

import { Badge, Button, Card, CardContent, CardHeader, CardTitle } from '@rbee/ui/atoms'
import { ExternalLink } from 'lucide-react'
import Image from 'next/image'

export interface WorkerDetailData {
  name: string
  description: string
  license: string
  image: string
  /** Address of its source code */
  source: string
  /** Model formats */
  formats: string[]
  builds: Array<{ label: string; platforms: string; needs?: string; install: string }>
}

export function WorkerDetail({ worker }: { worker: WorkerDetailData }) {
  return (
    <div className="grid grid-cols-1 lg:grid-cols-3 gap-6">
      <div className="lg:col-span-2 space-y-6">
        <div className="space-y-2">
          <h1 className="text-2xl font-bold tracking-tight">{worker.name}</h1>
          <p className="text-muted-foreground">{worker.description}</p>
        </div>

        <Card>
          <CardHeader>
            <CardTitle>Install</CardTitle>
          </CardHeader>
          <CardContent className="space-y-6">
            <p className="text-sm text-muted-foreground">
              A hive downloads the build for your device when you start a worker. To do only that:
            </p>
            {worker.builds.map((build) => (
              <div key={build.install} className="space-y-2">
                <div className="flex flex-wrap items-center gap-2">
                  <Badge variant="outline">{build.label}</Badge>
                  <span className="text-sm">{build.platforms}</span>
                </div>
                {build.needs && <p className="text-sm text-muted-foreground">Needs an {build.needs}</p>}
                <pre className="rounded-md bg-muted p-3 text-sm overflow-x-auto">
                  <code>{build.install}</code>
                </pre>
              </div>
            ))}
          </CardContent>
        </Card>
      </div>

      <div className="space-y-6">
        <div className="relative w-full aspect-square rounded-lg overflow-hidden">
          <Image src={worker.image} alt={worker.name} fill className="object-cover" />
        </div>
        <Card>
          <CardContent className="space-y-4">
            <div>
              <div className="text-sm text-muted-foreground mb-1">Model formats</div>
              <div className="flex flex-wrap gap-2">
                {worker.formats.map((format) => (
                  <Badge key={format} variant="outline">
                    {format.toUpperCase()}
                  </Badge>
                ))}
              </div>
            </div>
            <div>
              <div className="text-sm text-muted-foreground mb-1">License</div>
              <Badge variant="outline">{worker.license}</Badge>
            </div>
            <Button variant="outline" className="w-full" asChild>
              <a href={worker.source} target="_blank" rel="noopener noreferrer">
                <ExternalLink className="size-4" />
                Source code
              </a>
            </Button>
          </CardContent>
        </Card>
      </div>
    </div>
  )
}

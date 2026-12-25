import { Badge, Button, Card, Separator } from '@rbee/ui/atoms'
import { MarkdownContent } from '@rbee/ui/molecules'
import { Calendar, Code, Download, ExternalLink, Hash, Heart, Package, Shield } from 'lucide-react'
import { HUGGINGFACE_URL } from '@/lib/constants'
import { HFModelCard } from './HFModelCard'
import { ModelMetadataCard } from './ModelMetadataCard'

interface HFModelDetailData {
  id: string
  name: string
  author: string
  downloads: number
  likes: number
  tags: string[]
  pipeline_tag?: string | undefined
  library_name?: string | undefined
  sha?: string | undefined
  license?: string | undefined
  createdAt?: string | undefined
  lastModified?: string | undefined
  /** Its page on HuggingFace */
  externalUrl: string
  readmeMarkdown?: string | undefined
}

const formatDate = (dateString: string): string => {
  return new Date(dateString).toLocaleDateString('en-US', {
    year: 'numeric',
    month: 'long',
    day: 'numeric',
  })
}

export function HFModelDetail({ model }: { model: HFModelDetailData }) {
  return (
    <div className="space-y-6">
      {/* Main Content Grid - 3 columns: 2 for content, 1 for sidebar */}
      <div className="grid grid-cols-1 lg:grid-cols-3 gap-6">
        {/* Left Columns (span 2) - README & Main Content */}
        <div className="lg:col-span-2 space-y-6">
          {/* TEAM-464: README Documentation */}
          {model.readmeMarkdown && (
            <MarkdownContent
              markdown={model.readmeMarkdown}
              asCard={false}
              linkBase={`${HUGGINGFACE_URL}/${model.id}/blob/main/`}
              imageBase={`${HUGGINGFACE_URL}/${model.id}/resolve/main/`}
            />
          )}
        </div>

        {/* Right Column (span 1) - Details Sidebar */}
        <div className="lg:col-span-1 space-y-6">
          {/* Title, Author, Stats, and External Link */}
          <div className="space-y-4">
            <div>
              <h1 className="text-3xl font-bold tracking-tight mb-2">{model.name}</h1>
              {model.author && (
                <p className="text-lg text-muted-foreground">
                  by <span className="font-semibold">{model.author}</span>
                </p>
              )}
            </div>

            {/* Subtle Stats */}
            <div className="flex items-center gap-4 text-sm text-muted-foreground">
              {model.downloads > 0 && (
                <div className="flex items-center gap-1.5">
                  <Download className="size-4" />
                  <span>{model.downloads.toLocaleString()}</span>
                </div>
              )}
              {model.likes > 0 && (
                <div className="flex items-center gap-1.5">
                  <Heart className="size-4" />
                  <span>{model.likes.toLocaleString()}</span>
                </div>
              )}
            </div>

            <Button variant="outline" size="lg" className="w-full shadow-md hover:shadow-lg transition-all" asChild>
              <a href={model.externalUrl} target="_blank" rel="noopener noreferrer">
                <ExternalLink className="size-4 mr-2" />
                View on HuggingFace
              </a>
            </Button>
          </div>

          {/* Model Details Card */}
          <Card className="p-6 space-y-4 shadow-lg">
            <h3 className="font-semibold text-lg flex items-center gap-2">
              <Package className="size-5 text-primary" />
              Details
            </h3>
            <div className="space-y-3">
              <div>
                <div className="flex items-center justify-between py-2">
                  <div className="flex items-center gap-2 text-sm text-muted-foreground">
                    <Package className="size-4 text-purple-500" />
                    <span>Type</span>
                  </div>
                  <Badge variant="secondary" className="font-medium">
                    {model.pipeline_tag || 'Model'}
                  </Badge>
                </div>
                <Separator />
              </div>
              {model.license && (
                <div>
                  <div className="flex items-center justify-between py-2">
                    <div className="flex items-center gap-2 text-sm text-muted-foreground">
                      <Shield className="size-4 text-green-500" />
                      <span>License</span>
                    </div>
                    <Badge variant="secondary" className="font-medium">
                      {model.license}
                    </Badge>
                  </div>
                </div>
              )}
            </div>
          </Card>

          {/* TEAM-478: Basic Information - moved to sidebar */}
          <ModelMetadataCard
            title="Basic Information"
            items={[
              { label: 'Model ID', value: model.id, code: true },
              ...(model.author ? [{ label: 'Author', value: model.author }] : []),
              ...(model.pipeline_tag
                ? [{ label: 'Pipeline', value: model.pipeline_tag, icon: <Code className="size-4" /> }]
                : []),
              ...(model.sha
                ? [{ label: 'SHA', value: `${model.sha.substring(0, 12)}...`, icon: <Hash className="size-4" /> }]
                : []),
            ]}
          />

          {/* TEAM-478: Timeline - moved to sidebar */}
          {(model.createdAt || model.lastModified) && (
            <ModelMetadataCard
              title="Timeline"
              items={[
                ...(model.createdAt
                  ? [
                      {
                        label: 'Created',
                        value: formatDate(model.createdAt),
                        icon: <Calendar className="size-4" />,
                      },
                    ]
                  : []),
                ...(model.lastModified
                  ? [
                      {
                        label: 'Last Modified',
                        value: formatDate(model.lastModified),
                        icon: <Calendar className="size-4" />,
                      },
                    ]
                  : []),
              ]}
            />
          )}

          {/* TEAM-464: Model Card - Structured metadata from YAML frontmatter */}
          {(model.license || model.pipeline_tag || model.library_name) && (
            <HFModelCard license={model.license} pipelineTag={model.pipeline_tag} libraryName={model.library_name} />
          )}

          {/* Tags */}
          {model.tags.length > 0 && (
            <Card className="p-6 space-y-4 shadow-lg">
              <h3 className="font-semibold text-lg">Tags</h3>
              <div className="flex flex-wrap gap-2">
                {model.tags.slice(0, 10).map((tag) => (
                  <Badge
                    key={tag}
                    variant="outline"
                    className="text-xs hover:bg-primary hover:text-primary-foreground transition-colors cursor-default"
                  >
                    {tag}
                  </Badge>
                ))}
              </div>
            </Card>
          )}
        </div>
      </div>
    </div>
  )
}

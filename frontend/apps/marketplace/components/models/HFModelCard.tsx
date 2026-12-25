import { Badge, Card, Separator } from '@rbee/ui/atoms'
import { cn } from '@rbee/ui/utils'
import { BookOpen, Code, Shield } from 'lucide-react'

interface HFModelCardProps {
  pipelineTag: string | undefined
  libraryName: string | undefined
  license: string | undefined
}

export function HFModelCard({ pipelineTag, libraryName, license }: HFModelCardProps) {
  const items = [
    { icon: Code, label: 'Pipeline', value: pipelineTag, color: 'text-purple-500' },
    { icon: BookOpen, label: 'Library', value: libraryName, color: 'text-blue-500' },
    { icon: Shield, label: 'License', value: license, color: 'text-orange-500' },
  ].filter((item) => item.value)

  return (
    <Card className="p-6 space-y-4 shadow-lg">
      <h3 className="font-semibold text-lg flex items-center gap-2">
        <BookOpen className="size-5 text-primary" />
        Model Card
      </h3>

      <div className="space-y-3">
        {items.map(({ icon: Icon, label, value, color }, index) => (
          <div key={label}>
            <div className="flex items-center justify-between py-2">
              <div className="flex items-center gap-2 text-sm text-muted-foreground">
                <Icon className={cn('size-4', color)} />
                <span>{label}</span>
              </div>
              <Badge variant="secondary" className="font-medium">
                {value}
              </Badge>
            </div>
            {index < items.length - 1 && <Separator />}
          </div>
        ))}
      </div>
    </Card>
  )
}

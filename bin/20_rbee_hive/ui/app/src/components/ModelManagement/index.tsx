// TEAM-381: Model Management - Main component with clean composition
// Lists the models on this machine; new ones come from https://rbee.stream

import { useModelOperations, useModels } from '@rbee/rbee-hive-react'
import { Badge, Card, CardContent, CardDescription, CardHeader, CardTitle } from '@rbee/ui/atoms'
import { HardDrive } from 'lucide-react'
import { useState } from 'react'
import { DownloadedModelsView } from './DownloadedModelsView'
import { ModelDetailsPanel } from './ModelDetailsPanel'
import type { ModelInfo } from './types'

export function ModelManagement() {
  const { models, loading, error } = useModels()
  const [selectedModel, setSelectedModel] = useState<ModelInfo | null>(null)

  const { deleteModel, isPending } = useModelOperations()

  const handleDeleteModel = (modelId: string) => {
    deleteModel({ modelId })
  }

  return (
    <Card className="col-span-2">
      <CardHeader>
        <div className="flex items-center justify-between">
          <div>
            <CardTitle className="flex items-center gap-2">
              <HardDrive className="h-5 w-5" />
              Model Management
            </CardTitle>
            <CardDescription>Models downloaded to this machine</CardDescription>
          </div>
          <Badge variant="secondary">{models.length} Downloaded</Badge>
        </div>
      </CardHeader>

      <CardContent className="space-y-4">
        <DownloadedModelsView
          models={models}
          loading={loading}
          error={error}
          selectedModel={selectedModel}
          onSelect={setSelectedModel}
          onDelete={handleDeleteModel}
        />

        {/* Model Details Panel (always visible when model selected) */}
        {selectedModel && (
          <ModelDetailsPanel model={selectedModel} onDelete={handleDeleteModel} isPending={isPending} />
        )}
      </CardContent>
    </Card>
  )
}

// Re-export types for convenience
export type { ModelInfo } from './types'

// Model operations using TanStack Query mutations
// Consistent with useHiveOperations pattern

'use client'

import { HiveClient, init, OperationBuilder } from '@rbee/rbee-hive-sdk'
import { useMutation } from '@tanstack/react-query'

// Initialize WASM (same pattern as useHiveOperations)
let wasmInitialized = false
async function ensureWasmInit() {
  if (!wasmInitialized) {
    init()
    wasmInitialized = true
  }
}

// Create client instance (same pattern as useHiveOperations)
const hiveAddress = window.location.hostname
const hivePort = '7835'
const client = new HiveClient(`http://${hiveAddress}:${hivePort}`, hiveAddress)

export interface DeleteModelParams {
  modelId: string
}

export interface UseModelOperationsResult {
  deleteModel: (params: DeleteModelParams) => void
  isPending: boolean
  isSuccess: boolean
  isError: boolean
  error: Error | null
  reset: () => void
}

/**
 * Hook for model operations using TanStack Query mutations
 *
 * Follows the same pattern as useHiveOperations:
 * - Uses HiveClient from rbee-hive-sdk
 * - Uses OperationBuilder for type-safe operations
 * - Streams narration through submitAndStream
 * - Automatic loading states and error handling
 *
 * @returns Mutation functions and state
 *
 * @example
 * ```tsx
 * const { deleteModel, isPending } = useModelOperations()
 *
 * <button onClick={() => deleteModel({ modelId: 'meta-llama-Llama-2-7b' })} disabled={isPending}>
 *   {isPending ? 'Deleting...' : 'Delete'}
 * </button>
 * ```
 */
export function useModelOperations(): UseModelOperationsResult {
  const deleteMutation = useMutation<any, Error, DeleteModelParams>({
    mutationFn: async ({ modelId }) => {
      await ensureWasmInit()
      const hiveId = client.hiveId
      const op = OperationBuilder.modelDelete(hiveId, modelId)
      const lines: string[] = []

      await client.submitAndStream(op, (line: string) => {
        if (line !== '[DONE]') {
          lines.push(line)
          console.log('[Hive] Model delete:', line)
        }
      })

      return { modelId }
    },
    retry: 1,
    retryDelay: 1000,
  })

  return {
    deleteModel: deleteMutation.mutate,
    isPending: deleteMutation.isPending,
    isSuccess: deleteMutation.isSuccess,
    isError: deleteMutation.isError,
    error: deleteMutation.error,
    reset: deleteMutation.reset,
  }
}

// The queen of this machine. Errors of commands also come as messages in the narration panel.

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { commands } from '@/generated/bindings'
import { dataOf, whileExecuting } from './commandUtils'

const queenKey = ['queen'] as const

export function useQueen() {
  return useQuery({ queryKey: queenKey, queryFn: () => dataOf(commands.queenStatus()), gcTime: 30 * 1000 })
}

export function useQueenActions() {
  const queryClient = useQueryClient()
  const { mutate } = useMutation({
    mutationFn: whileExecuting,
    onSettled: () => queryClient.invalidateQueries({ queryKey: queenKey }),
  })

  return {
    start: () => mutate(() => dataOf(commands.queenStart())),
    stop: () => mutate(() => dataOf(commands.queenStop())),
  }
}

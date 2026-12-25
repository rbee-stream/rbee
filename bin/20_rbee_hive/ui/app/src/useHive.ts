import {
  getDevices,
  type HiveSnapshot,
  type JobOutcome,
  listInstalledWorkers,
  listModels,
  needsPairing,
  type OnProgress,
  OtherVersionError,
  subscribe,
  type WorkerInfo,
} from '@rbee/client'
import { skipToken, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect, useRef, useState } from 'react'

/** The hive serves this page. */
export const HIVE_URL = window.location.origin

export const useDevices = () => useQuery({ queryKey: ['devices'], queryFn: () => getDevices(HIVE_URL) })

export const useModels = () =>
  useQuery({
    queryKey: ['models'],
    queryFn: () => listModels(HIVE_URL),
    refetchInterval: ({ state }) => (state.data?.some((model) => model.state === 'downloading') ? 3000 : false),
  })

// Filled by `useConnection`: the hive tells each change of its workers.
export const useWorkers = () => useQuery<WorkerInfo[]>({ queryKey: ['workers'], queryFn: skipToken })

export const useInstalledWorkers = () =>
  useQuery({ queryKey: ['installed'], queryFn: () => listInstalledWorkers(HIVE_URL) })

/**
 * Whether the hive answers (null until that is known), and what keeps this page from it: this browser is not paired, or
 * the hive was updated. Keeps the workers up to date, and reads the lists again after a loss.
 */
export function useConnection() {
  const client = useQueryClient()
  const lost = useRef(false)
  const [connected, setConnected] = useState<boolean | null>(null)
  const [error, setError] = useState<unknown>()

  useEffect(
    () =>
      subscribe(
        HIVE_URL,
        ({ workers }: HiveSnapshot) => client.setQueryData(['workers'], workers),
        (now, error) => {
          setConnected(now)
          setError(error)
          if (now && lost.current) void client.invalidateQueries()
          lost.current = !now
        },
      ),
    [client],
  )
  return {
    connected,
    unpaired: needsPairing(error),
    otherVersion: error instanceof OtherVersionError ? error.message : undefined,
  }
}

/** One change of the hive at a time, sent once. All lists are read again when it ended, however it ended. */
export function useChange<Input = void>(change: (input: Input, onProgress: OnProgress) => Promise<unknown>) {
  const client = useQueryClient()
  const [progress, setProgress] = useState('')
  const { mutate, isPending, error, reset } = useMutation({
    mutationFn: (input: Input) =>
      change(input, (message, percent) =>
        setProgress(percent === undefined ? message : `${message} (${Math.round(percent)}%)`),
      ),
    retry: false,
    onMutate: () => setProgress(''),
    onSettled: () => client.invalidateQueries(),
  })
  return { run: mutate, pending: isPending, error, clear: reset, progress: isPending ? progress : '' }
}

/** Turns a failed job into an error. */
export async function succeed(job: Promise<JobOutcome>): Promise<void> {
  const outcome = await job
  if (outcome.end === 'failed') throw new Error(outcome.message)
}

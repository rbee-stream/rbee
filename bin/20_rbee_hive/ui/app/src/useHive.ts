import {
  getDevices,
  type JobOutcome,
  listInstalledWorkers,
  listModels,
  listWorkers,
  type OnProgress,
  subscribe,
} from '@rbee/client'
import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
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

// A worker can stop by itself.
export const useWorkers = () =>
  useQuery({ queryKey: ['workers'], queryFn: () => listWorkers(HIVE_URL), refetchInterval: 10_000 })

export const useInstalledWorkers = () =>
  useQuery({ queryKey: ['installed'], queryFn: () => listInstalledWorkers(HIVE_URL) })

/**
 * The hive's name, whether it answers (null until that is known), and whether it refuses because this browser is not
 * paired. The lists are read again after a loss.
 */
export function useConnection() {
  const client = useQueryClient()
  const lost = useRef(false)
  const [name, setName] = useState<string | null>(null)
  const [connected, setConnected] = useState<boolean | null>(null)
  const [unpaired, setUnpaired] = useState(false)

  useEffect(
    () =>
      subscribe(
        HIVE_URL,
        (snapshot) => setName(snapshot.machines[0]?.id ?? null),
        (now, refused) => {
          setConnected(now)
          setUnpaired(refused)
          if (now && lost.current) void client.invalidateQueries()
          lost.current = !now
        },
      ),
    [client],
  )
  return { name, connected, unpaired }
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

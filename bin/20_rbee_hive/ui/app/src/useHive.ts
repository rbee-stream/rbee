import {
  type HiveSnapshot,
  type JobOutcome,
  LostConnectionError,
  needsPairing,
  type OnProgress,
  subscribe,
} from '@rbee/client'
import { skipToken, useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { useEffect, useState } from 'react'

/** The hive serves this page. */
export const HIVE_URL = window.location.origin

const STATE = ['state']

/** The hive tells each change of all that it knows; `useConnection` stores it. Undefined until the first one. */
const useSnapshot = <Part extends keyof HiveSnapshot>(part: Part) =>
  useQuery<HiveSnapshot, Error, HiveSnapshot[Part]>({
    queryKey: STATE,
    queryFn: skipToken,
    select: (snapshot) => snapshot[part],
  }).data

export const useDevices = () => useSnapshot('devices')
export const useModels = () => useSnapshot('models')
export const useWorkers = () => useSnapshot('workers')
export const useInstalledWorkers = () => useSnapshot('installed')

/**
 * Whether the hive answers (null until that is known), and what keeps this page from it: this browser is not paired, or
 * the hive answers with an error. Keeps the state of the hive up to date.
 */
export function useConnection() {
  const client = useQueryClient()
  const [connected, setConnected] = useState<boolean | null>(null)
  const [error, setError] = useState<Error>()

  useEffect(
    () =>
      subscribe(
        HIVE_URL,
        (snapshot: HiveSnapshot) => client.setQueryData(STATE, snapshot),
        (now, error) => {
          setConnected(now)
          setError(error)
        },
      ),
    [client],
  )
  return {
    connected,
    unpaired: needsPairing(error),
    refusal: error instanceof LostConnectionError ? undefined : error?.message,
  }
}

/** One change of the hive at a time, sent once */
export function useChange<Input = void>(change: (input: Input, onProgress: OnProgress) => Promise<unknown>) {
  const [progress, setProgress] = useState('')
  const { mutate, isPending, error, reset } = useMutation({
    mutationFn: (input: Input) =>
      change(input, (message, percent) =>
        setProgress(percent === undefined ? message : `${message} (${Math.round(percent)}%)`),
      ),
    retry: false,
    onMutate: () => setProgress(''),
  })
  return { run: mutate, pending: isPending, error, clear: reset, progress: isPending ? progress : '' }
}

/** Turns a failed job into an error. */
export async function succeed(job: Promise<JobOutcome>): Promise<void> {
  const outcome = await job
  if (outcome.end === 'failed') throw new Error(outcome.message)
}

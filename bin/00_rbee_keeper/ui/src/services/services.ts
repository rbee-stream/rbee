// The queen and the hives: how the window asks for their state and gives them commands

import {
  type MutationFilters,
  type QueryClient,
  type QueryKey,
  useIsMutating,
  useMutation,
  useMutationState,
  useQuery,
  useQueryClient,
} from '@tanstack/react-query'
import { commands, type Page, type Result, type ServiceState } from '@/generated/bindings'

export const LOCALHOST = 'localhost'

type Command<T = unknown> = () => Promise<Result<T, string>>

export interface Service {
  title: string
  /** Of all that is known about this service, and of its commands */
  key: QueryKey
  status: Command<ServiceState>
  /** Where its web page is, and the token for that */
  page: Command<Page>
  /** For one on this machine: which it is. It has a page only while it runs. */
  local?: 'queen' | 'hive'
  start: Command
  stop: Command
  restart?: Command
  uninstall?: Command
}

export const queen: Service = {
  title: 'Queen',
  key: ['queen'],
  status: commands.queenStatus,
  page: commands.queenPage,
  local: 'queen',
  start: commands.queenStart,
  stop: commands.queenStop,
}

export function hive(name: string): Service {
  return {
    title: `${name} Hive`,
    key: ['hive', name],
    status: () => commands.hiveStatus(name),
    page: () => commands.hivePage(name),
    ...(name === LOCALHOST ? { local: 'hive' as const } : {}),
    start: () => commands.hiveStart(name),
    stop: () => commands.hiveStop(name),
    restart: () => commands.hiveRestart(name),
    uninstall: () => commands.hiveUninstall(name),
  }
}

const MACHINES = ['machines']

function resultValue<T>(result: Result<T, string>): T {
  if (result.status === 'error') throw new Error(result.error)
  return result.data
}

/** The value of a command. Throws its error. */
export const unwrap = async <T>(command: Promise<Result<T, string>>): Promise<T> => resultValue(await command)

/** The machines on the list, of which this one is always one. Asks none of them. */
export function useMachines() {
  return useQuery({
    queryKey: MACHINES,
    // When it fails, the last list stays beside the error.
    queryFn: () => unwrap(commands.machineList()),
    // The address of the hive on this machine changes when that is started or stopped from a terminal. Without a list,
    // asking again would make the error come and go.
    refetchInterval: ({ state: { data } }) => (data ? 2000 : false),
  })
}

/** The names in the ssh configuration of machines that are not on the list. Asks none of them. */
export function useSshHosts() {
  return useQuery({ queryKey: [...MACHINES, 'ssh-hosts'], queryFn: () => unwrap(commands.sshHosts()) })
}

// The next two are asked again and again. They keep a failed answer as data, and `select` makes it an error: a query
// that has only an error forgets it each time it asks again, so its message would come and go.

const runs = (answer?: Result<ServiceState, string>) => answer?.status === 'ok' && answer.data === 'running'

/** Whether a service runs. A hive on another machine is asked over ssh. */
export function useStatus(service: Service) {
  return useQuery({
    queryKey: [...service.key, 'status'],
    queryFn: async ({ client, queryKey }) => {
      const answer = await service.status()
      // Started or stopped since, as from a terminal: why an earlier command failed is no news any more.
      if (runs(answer) !== runs(client.getQueryData(queryKey))) forgetErrors(client, service.key)
      return answer
    },
    select: resultValue,
    refetchInterval: ({ state: { data } }) => {
      if (data?.status === 'ok' && data.data === 'starting') return 1000
      // On this machine it can stop by itself or from a terminal, and asking takes no ssh.
      return service.local ? 2000 : false
    },
  })
}

/** Where the page of a service is. Known without asking the service. An error when it does not run on this machine. */
export function usePage(service: Service) {
  return useQuery({
    queryKey: [...service.key, 'page'],
    queryFn: async () => {
      const page = await service.page()
      const devPage = service.local && import.meta.env.DEV_PAGES?.[service.local]
      return devPage && page.status === 'ok' ? { ...page, data: { ...page.data, url: devPage } } : page
    },
    select: resultValue,
    // On this machine it can be stopped from a terminal, and started there with another address or token.
    refetchInterval: ({ state: { data } }) => (service.local || data?.status === 'error' ? 1000 : false),
  })
}

/** After a command of a service, also one that failed: it can do a part of its work. */
async function readAgain(client: QueryClient, key: QueryKey) {
  await client.invalidateQueries({ queryKey: MACHINES })
  await client.invalidateQueries({ queryKey: key })
}

/** The newest command that fits `filters`, also of one that another page started */
function useNewest(filters: MutationFilters) {
  return useMutationState({
    filters,
    select: ({ state: { variables, status, error } }) => ({ variables, status, error }),
  }).at(-1)
}

/** Forget the commands of a service that failed. One that still runs stays, also while it asks for the state. */
function forgetErrors(client: QueryClient, key: QueryKey) {
  const cache = client.getMutationCache()
  for (const mutation of cache.findAll({ mutationKey: key, status: 'error' })) cache.remove(mutation)
}

/** Run a command of a service. Meanwhile it is busy, in every place that shows it. */
export function useAction({ key }: Service) {
  const client = useQueryClient()
  const { mutate } = useMutation({
    mutationKey: key,
    mutationFn: (command: Command) => unwrap(command()),
    gcTime: Infinity, // for useNewest
    onSettled: () => readAgain(client, key),
  })
  const busy = useIsMutating({ mutationKey: key }) > 0
  const error = useNewest({ mutationKey: key })?.error
  return { run: (command: Command) => mutate(command), busy, error, forgetError: () => forgetErrors(client, key) }
}

const INSTALL = 'install'

/** Install a hive on a machine and start it, which puts the machine on the list. Meanwhile that hive is busy. */
export function useInstall(name: string) {
  const client = useQueryClient()
  const { key } = hive(name)
  const { mutate } = useMutation({
    mutationKey: [...key, INSTALL],
    mutationFn: (name: string) => unwrap(commands.hiveInstall(name)),
    gcTime: Infinity, // for useNewest
    onSettled: () => readAgain(client, key),
  })
  const busy = useIsMutating({ mutationKey: key }) > 0
  return { install: () => mutate(name), busy }
}

/** The machine and the state of the newest install, also of one that was started before the page was left */
export function useLastInstall() {
  const last = useNewest({ predicate: ({ options }) => options.mutationKey?.[2] === INSTALL })
  return last && { ...last, name: last.variables as string }
}

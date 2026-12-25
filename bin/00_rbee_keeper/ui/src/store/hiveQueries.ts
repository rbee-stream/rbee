// The machines with a hive, and the commands for them. Errors of commands also come as messages in the narration panel.

import { useMutation, useQuery, useQueryClient } from '@tanstack/react-query'
import { commands } from '@/generated/bindings'
import { dataOf, whileExecuting } from './commandUtils'

export const LOCALHOST = 'localhost'

const hiveKeys = {
  all: ['hives'] as const,
  machines: ['hives', 'machines'] as const,
  sshHosts: ['hives', 'ssh-hosts'] as const,
  status: (name: string) => ['hives', 'status', name] as const,
}

/** The machines on the list, of which this one is always one. Asks none of them. */
export function useMachines() {
  return useQuery({ queryKey: hiveKeys.machines, queryFn: () => dataOf(commands.machineList()) })
}

/** The names in the ssh configuration. Asks none of them. */
export function useSshHosts() {
  return useQuery({ queryKey: hiveKeys.sshHosts, queryFn: () => dataOf(commands.sshHosts()) })
}

/** Whether the hive of one machine is installed and runs. Another machine is asked over ssh. */
export function useHive(name: string) {
  return useQuery({
    queryKey: hiveKeys.status(name),
    queryFn: () => dataOf(commands.hiveStatus(name)),
    gcTime: 30 * 1000,
    retry: false,
  })
}

export function useHiveActions() {
  const queryClient = useQueryClient()
  const { mutate } = useMutation({
    mutationFn: whileExecuting,
    // Also after an error: a hive can be installed and not start.
    onSettled: () => queryClient.invalidateQueries({ queryKey: hiveKeys.all }),
  })

  return {
    start: (name: string) => mutate(() => dataOf(commands.hiveStart(name))),
    stop: (name: string) => mutate(() => dataOf(commands.hiveStop(name))),
    uninstall: (name: string) => mutate(() => dataOf(commands.hiveUninstall(name))),
    /** The start puts the machine on the list. */
    installAndStart: (name: string) =>
      mutate(async () => {
        await dataOf(commands.hiveInstall(name))
        await dataOf(commands.hiveStart(name))
      }),
  }
}

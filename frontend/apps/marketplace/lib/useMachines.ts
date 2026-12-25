'use client'

// The user's connected machines, kept in this browser.
// rbee.stream has no accounts: the list of machines lives in localStorage, and live
// status comes straight from each machine's rbee-hive.

import {
  checkHealth,
  getDevices,
  type HiveDevice,
  HivePairingError,
  type HivePairingReason,
  OtherVersionError,
  unpairHive,
} from '@rbee/client'
import { useCallback, useEffect, useState, useSyncExternalStore } from 'react'

export interface Machine {
  id: string
  name: string
  url: string
  addedAt: string
}

export interface MachineStatus {
  online: boolean | null // null = not checked yet
  devices: HiveDevice[]
  /** Set when the machine is online but won't take orders from this browser until it pairs. */
  pairing?: HivePairingReason
  /** Set when the machine is online but speaks another protocol than this page: which of them to update. */
  otherVersion?: string
}

/** Whether a machine is online and takes orders from this page. */
export const isUsable = (status: MachineStatus | undefined) =>
  Boolean(status?.online && !status.pairing && !status.otherVersion)

const STORAGE_KEY = 'rbee.machines.v1'
const CHANGE_EVENT = 'rbee:machines'
const EMPTY: Machine[] = []

let cachedRaw: string | null = null
let cachedList: Machine[] = EMPTY

function readMachines(): Machine[] {
  let raw: string | null = null
  try {
    raw = window.localStorage.getItem(STORAGE_KEY)
  } catch {
    return EMPTY
  }
  if (raw === cachedRaw) return cachedList
  cachedRaw = raw
  try {
    const parsed = raw ? (JSON.parse(raw) as Machine[]) : EMPTY
    cachedList = Array.isArray(parsed) ? parsed : EMPTY
  } catch {
    cachedList = EMPTY
  }
  return cachedList
}

function writeMachines(machines: Machine[]) {
  try {
    window.localStorage.setItem(STORAGE_KEY, JSON.stringify(machines))
  } catch {
    // Storage blocked (private mode): the change lasts until reload.
    cachedRaw = null
    cachedList = machines
  }
  window.dispatchEvent(new Event(CHANGE_EVENT))
}

function subscribe(onChange: () => void) {
  window.addEventListener('storage', onChange)
  window.addEventListener(CHANGE_EVENT, onChange)
  return () => {
    window.removeEventListener('storage', onChange)
    window.removeEventListener(CHANGE_EVENT, onChange)
  }
}

export function addMachine(name: string, url: string): Machine {
  const machines = readMachines()
  const existing = machines.find((m) => m.url === url)
  if (existing) {
    writeMachines(machines.map((m) => (m.url === url ? { ...m, name } : m)))
    return { ...existing, name }
  }
  const machine: Machine = { id: crypto.randomUUID(), name, url, addedAt: new Date().toISOString() }
  writeMachines([...machines, machine])
  return machine
}

export function removeMachine(id: string) {
  const machine = readMachines().find((m) => m.id === id)
  writeMachines(readMachines().filter((m) => m.id !== id))
  // Revoke this browser's token on the machine too (best effort).
  if (machine) void unpairHive(machine.url)
}

/** Saved machines, re-rendering when they change (in this tab or another). */
export function useMachineList(): Machine[] {
  return useSyncExternalStore(subscribe, readMachines, () => EMPTY)
}

const POLL_MS = 15000

/** Saved machines plus live status, polled while the page is open. */
export function useMachines() {
  const machines = useMachineList()
  const [status, setStatus] = useState<Record<string, MachineStatus>>({})

  const refresh = useCallback(async (list: Machine[]) => {
    await Promise.all(
      list.map(async (m) => {
        const online = await checkHealth(m.url)
        let devices: HiveDevice[] | undefined
        const refusal: Pick<MachineStatus, 'pairing' | 'otherVersion'> = {}
        if (online) {
          try {
            devices = await getDevices(m.url)
          } catch (error) {
            if (error instanceof HivePairingError) refusal.pairing = error.reason
            if (error instanceof OtherVersionError) refusal.otherVersion = error.message
          }
        }
        setStatus((prev) => ({
          ...prev,
          // One failed request does not mean that the devices are gone.
          [m.id]: { online, devices: devices ?? prev[m.id]?.devices ?? [], ...refusal },
        }))
      }),
    )
  }, [])

  useEffect(() => {
    void refresh(machines)
    const timer = setInterval(() => void refresh(machines), POLL_MS)
    return () => clearInterval(timer)
  }, [machines, refresh])

  const onlineCount = machines.filter((m) => status[m.id]?.online).length
  // Stable between renders, so callers can list it as an effect dependency.
  const refreshAll = useCallback(() => refresh(machines), [machines, refresh])
  return { machines, status, onlineCount, refresh: refreshAll }
}

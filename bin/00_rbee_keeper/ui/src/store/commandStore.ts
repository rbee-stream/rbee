// TEAM-294: Zustand store for command execution state
import { create } from 'zustand'

interface CommandState {
  isExecuting: boolean
  setIsExecuting: (isExecuting: boolean) => void
}

export const useCommandStore = create<CommandState>((set) => ({
  isExecuting: false,
  setIsExecuting: (isExecuting) => set({ isExecuting }),
}))

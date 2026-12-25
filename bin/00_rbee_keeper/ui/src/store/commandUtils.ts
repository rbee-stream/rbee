import type { Result } from '@/generated/bindings'
import { useCommandStore } from './commandStore'

/** The value of a command. Throws its error. */
export async function dataOf<T>(command: Promise<Result<T, string>>): Promise<T> {
  const result = await command
  if (result.status === 'error') throw new Error(result.error)
  return result.data
}

/** Run something for the user, during which all buttons for commands are off. Its error is thrown on. */
export async function whileExecuting(run: () => Promise<unknown>): Promise<void> {
  const { setIsExecuting } = useCommandStore.getState()
  setIsExecuting(true)
  try {
    await run()
  } finally {
    setIsExecuting(false)
  }
}

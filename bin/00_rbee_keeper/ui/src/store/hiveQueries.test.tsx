import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { act, renderHook, waitFor } from '@testing-library/react'
import type { ReactNode } from 'react'
import { expect, test, vi } from 'vitest'
import { commands } from '@/generated/bindings'
import { useCommandStore } from './commandStore'
import { useHiveActions } from './hiveQueries'

vi.mock('@/generated/bindings', () => ({ commands: { hiveInstall: vi.fn(), hiveStart: vi.fn() } }))

test('a hive that could not be installed is not started', async () => {
  const client = new QueryClient()
  const wrapper = ({ children }: { children: ReactNode }) => (
    <QueryClientProvider client={client}>{children}</QueryClientProvider>
  )
  const { result } = renderHook(() => useHiveActions(), { wrapper })
  const idle = () => waitFor(() => expect(useCommandStore.getState().isExecuting).toBe(false))

  vi.mocked(commands.hiveInstall).mockResolvedValue({ status: 'error', error: 'no connection' })
  act(() => result.current.installAndStart('gpu'))
  await waitFor(() => expect(commands.hiveInstall).toHaveBeenCalledWith('gpu'))
  await idle()
  expect(commands.hiveStart).not.toHaveBeenCalled()

  vi.mocked(commands.hiveInstall).mockResolvedValue({ status: 'ok', data: null })
  vi.mocked(commands.hiveStart).mockResolvedValue({ status: 'ok', data: null })
  act(() => result.current.installAndStart('gpu'))
  await waitFor(() => expect(commands.hiveStart).toHaveBeenCalledWith('gpu'))
  await idle()
})

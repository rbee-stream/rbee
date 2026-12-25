// @vitest-environment jsdom

import capabilities from '@rbee/client/fixtures/capabilities.json'
import type { Device } from '@rbee/client/generated'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import type { CatalogModel } from '@/lib/catalog'
import { fakeHives, STATE } from '@/testing'
import { ModelCatalog } from './ModelCatalog'

const HUGE: CatalogModel = {
  id: 'a/huge',
  name: 'huge',
  org: 'a',
  kind: 'chat',
  gated: false,
  size: { file: 'huge-Q4_K_M.gguf', bytes: 90e9, memoryGb: 100, leastMemoryGb: 70 },
}

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

it('says that a model is too big only when each machine told its memory', async () => {
  const { gpu } = fakeHives('gpu')
  gpu.state = { ...STATE, devices: [] }
  render(<ModelCatalog models={[HUGE]} />)
  expect(screen.getByText('Hand-picked first, then most downloaded')).toBeTruthy()
  fireEvent.click(screen.getByRole('checkbox'))
  await vi.waitFor(() => expect(gpu.followers).toBe(1))
  await new Promise((resolve) => setTimeout(resolve, 20))
  expect(screen.getByText('huge')).toBeTruthy()
  expect(screen.queryByText(/Too big/)).toBeNull()

  gpu.tell({ devices: capabilities.devices as Device[] })
  await vi.waitFor(() => expect(screen.queryByText('huge')).toBeNull())
  fireEvent.click(screen.getByRole('checkbox'))
  expect(screen.getByText('Too big for your machines')).toBeTruthy()
})

// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { UpstreamError } from '@/lib/upstream'
import ModelsError from './error'

afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

it('asks the server again', () => {
  const reload = vi.fn()
  vi.stubGlobal('location', { reload })
  render(<ModelsError error={new UpstreamError('HuggingFace', 500)} />)
  expect(screen.getByRole('alert').textContent).toContain('did not answer as it should')
  fireEvent.click(screen.getByRole('button', { name: 'Try again' }))
  expect(reload).toHaveBeenCalledOnce()
})

import { ThemeToggle } from '@rbee/ui/molecules'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { ServiceFrame } from './ServiceFrame'

beforeEach(() => {
  vi.stubGlobal('localStorage', { setItem: () => {} })
  document.documentElement.className = 'light'
})
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

it('posts the theme to its page on every load and when the user changes it', async () => {
  render(
    <>
      <ThemeToggle />
      <ServiceFrame src="http://localhost:7835" title="hive" />
    </>,
  )
  const frame = screen.getByTitle<HTMLIFrameElement>('hive')
  const post = vi.fn()
  Object.defineProperty(frame, 'contentWindow', { value: { postMessage: post } })
  const posted = (theme: string) => [{ type: 'theme', theme }, 'http://localhost:7835']

  fireEvent.load(frame)
  expect(post.mock.calls).toEqual([posted('light')])
  fireEvent.click(screen.getByRole('button', { name: 'Toggle theme' }))
  await vi.waitFor(() => expect(post).toHaveBeenLastCalledWith(...posted('dark')))
  post.mockClear()
  fireEvent.load(frame)
  expect(post.mock.calls).toEqual([posted('dark')])
})

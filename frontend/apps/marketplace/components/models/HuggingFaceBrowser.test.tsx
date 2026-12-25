// @vitest-environment jsdom
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { useSyncExternalStore } from 'react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import recorded from '@/lib/fixtures/huggingface.json'
import { HuggingFaceBrowser } from './HuggingFaceBrowser'

const address = vi.hoisted(() => ({ query: '', visited: [] as string[], changed: () => {} }))
vi.mock('next/navigation', () => ({
  useSearchParams: () => {
    const subscribe = (changed: () => void) => {
      address.changed = changed
      return () => {}
    }
    return new URLSearchParams(useSyncExternalStore(subscribe, () => address.query))
  },
}))

/** What Next does with pushState: it tells useSearchParams at once */
const pushState = (_state: unknown, _title: string, href?: string | URL | null) => {
  address.visited.push(String(href))
  address.query = String(href).split('?')[1] ?? ''
  address.changed()
}

const asked: URL[] = []
let answer: (url: URL) => Response
beforeEach(() => {
  vi.useFakeTimers()
  asked.length = 0
  address.query = ''
  address.visited = []
  vi.spyOn(window.history, 'pushState').mockImplementation(pushState)
  answer = () => Response.json([recorded.gated.model])
  vi.stubGlobal('fetch', async (url: string) => {
    asked.push(new URL(url))
    return answer(new URL(url))
  })
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

const pass = (ms = 0) => act(() => vi.advanceTimersByTimeAsync(ms))

it('searches for what the address says, and labels a gated model', async () => {
  address.query = 'search=gemma&languages=en,fr'
  render(<HuggingFaceBrowser />)
  await pass()
  expect(asked.map((url) => url.searchParams.get('search'))).toEqual(['gemma'])
  expect(asked[0]?.searchParams.getAll('filter')).toEqual(['gguf', 'en', 'fr'])
  expect((screen.getByRole('searchbox') as HTMLInputElement).value).toBe('gemma')
  expect(screen.getByText('Gated')).toBeTruthy()
  expect(screen.queryByText('Adult')).toBeNull()
  await pass(5000)
  expect(address.visited).toEqual([])
})

it('waits for a pause in typing, and Clear empties field and address', async () => {
  render(<HuggingFaceBrowser />)
  await pass()
  for (const text of ['l', 'll', 'lla']) {
    fireEvent.change(screen.getByRole('searchbox'), { target: { value: text } })
    await pass(200)
  }
  expect(asked).toHaveLength(1)
  await pass(200)
  expect(address.visited).toEqual(['/models/huggingface?search=lla'])
  expect(asked).toHaveLength(2)
  fireEvent.click(screen.getByRole('button', { name: 'Clear' }))
  await pass(1000)
  expect((screen.getByRole('searchbox') as HTMLInputElement).value).toBe('')
  expect(address.visited).toEqual(['/models/huggingface?search=lla', '/models/huggingface'])
})

it('does not send what was typed just before Clear', async () => {
  address.query = 'languages=en'
  render(<HuggingFaceBrowser />)
  await pass()
  fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'llama' } })
  await pass(100)
  fireEvent.click(screen.getByRole('button', { name: 'Clear' }))
  await pass(1000)
  expect((screen.getByRole('searchbox') as HTMLInputElement).value).toBe('')
  expect(address.visited).toEqual(['/models/huggingface'])
})

it('keeps every change when they follow each other quickly', async () => {
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  )
  render(<HuggingFaceBrowser />)
  await pass()
  fireEvent.change(screen.getByRole('searchbox'), { target: { value: 'llama' } })
  await pass(300)
  fireEvent.click(screen.getByRole('button', { name: 'Any' }))
  for (const name of ['English', 'French']) fireEvent.click(screen.getByRole('checkbox', { name }))
  expect(address.visited.at(-1)).toBe('/models/huggingface?search=llama&languages=en%2Cfr')
})

it('says that models could not be loaded, and tries again', async () => {
  vi.spyOn(console, 'error').mockImplementation(() => {})
  answer = () => new Response('', { status: 500 })
  render(<HuggingFaceBrowser />)
  await pass()
  expect(screen.getByRole('alert').textContent).toContain('Could not load')
  expect(screen.queryByText(/No models found/)).toBeNull()
  answer = () => Response.json([])
  fireEvent.click(screen.getByRole('button', { name: 'Try again' }))
  await pass()
  expect(screen.queryByRole('alert')).toBeNull()
  expect(screen.getByText(/No models found/)).toBeTruthy()
})

it('loads more until there is no next page', async () => {
  const { link, models } = recorded.trending
  answer = ({ searchParams }) =>
    searchParams.has('cursor')
      ? Response.json([models[1], recorded.gated.model])
      : Response.json(models, { headers: { link } })
  render(<HuggingFaceBrowser />)
  await pass()
  expect(screen.getByText('2 models')).toBeTruthy()
  fireEvent.click(screen.getByRole('button', { name: 'Load more' }))
  await pass()
  expect(screen.getByText('3 models')).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Load more' })).toBeNull()
})

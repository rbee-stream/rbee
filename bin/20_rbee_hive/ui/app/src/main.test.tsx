import { answering } from '@rbee/client/fake-answer'
import state from '@rbee/client/fixtures/hive_state.json'
import { screen, waitFor } from '@testing-library/react'
import { expect, it, vi } from 'vitest'
// Loaded here, since on a busy machine that takes longer than a test may.
import './App.tsx'

it('uses the token that the desktop app puts in its address, and clears that', async () => {
  vi.stubGlobal('localStorage', { getItem: () => null, setItem: () => {} })
  const sent: (string | null)[] = []
  vi.stubGlobal(
    'fetch',
    answering(async (_: string, init: RequestInit = {}) => {
      sent.push(new Headers(init.headers).get('authorization'))
      // The state, and nothing that ends the stream
      const data = new TextEncoder().encode(`data: ${JSON.stringify(state)}\n\n`)
      return new Response(new ReadableStream({ start: (stream) => stream.enqueue(data) }))
    }),
  )
  document.body.innerHTML = '<div id="root"></div>'
  window.history.replaceState(null, '', '/?tab=1#token=a%2Bb%2Fc')

  await import('./main')
  expect(window.location.href).toBe(`${window.location.origin}/?tab=1`)
  expect(await screen.findByRole('region', { name: 'Devices' })).toBeTruthy()
  await waitFor(() => expect(new Set(sent)).toEqual(new Set(['Bearer a+b/c'])))
})

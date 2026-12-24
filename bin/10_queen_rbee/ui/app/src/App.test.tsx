import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import App from './App'

let send: (event: unknown) => void
let drop: () => void
let reachable: boolean
/** The key that the queen asks for, when it does */
let key: string | null

beforeEach(() => {
  reachable = true
  key = null
  const stored = new Map<string, string>()
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => stored.get(key) ?? null,
    setItem: (key: string, value: string) => stored.set(key, value),
  })
  vi.stubGlobal('fetch', async (url: string, init: RequestInit = {}) => {
    if (!reachable) throw new TypeError('Failed to fetch')
    if (key && new Headers(init.headers).get('authorization') !== `Bearer ${key}`) {
      return Response.json({ error: 'token_required', message: '' }, { status: 401 })
    }
    if (url === `${window.location.origin}/v1/models`) return Response.json({ data: [] })
    expect(url).toBe(`${window.location.origin}/v1/heartbeats/stream`)
    return new Response(
      new ReadableStream({
        start(controller) {
          send = (event) =>
            controller.enqueue(new TextEncoder().encode(`event: heartbeat\ndata: ${JSON.stringify(event)}\n\n`))
          drop = () => controller.close()
          send({ type: 'queen', hive_ids: ['gpu', 'mac'], workers_online: 1, hives_online: 2 })
          send({
            type: 'hive_telemetry',
            hive_id: 'gpu',
            workers: [{ pid: 76, group: 'llm', instance: '8080', model: 'org/repo' }],
          })
        },
      }),
    )
  })
})
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

it('shows the machines and their workers, and drops a machine that left', async () => {
  render(<App />)
  const gpu = within(await screen.findByRole('region', { name: 'gpu' }))
  expect(await gpu.findByText('org/repo')).toBeTruthy()
  expect(gpu.getByText('1 worker')).toBeTruthy()
  expect(within(screen.getByRole('region', { name: 'mac' })).getByText('0 workers')).toBeTruthy()
  send({ type: 'queen', hive_ids: ['mac'] })
  await vi.waitFor(() => expect(screen.queryByRole('region', { name: 'gpu' })).toBeNull())
})

it('says that the connection is lost, keeps what it knew, and recovers', async () => {
  render(<App />)
  await screen.findByText('org/repo')
  drop()
  expect((await screen.findByRole('alert')).textContent).toContain('Lost the connection to the queen')
  expect(screen.getByText('org/repo')).toBeTruthy()
  await vi.waitFor(() => expect(screen.getByText('Connected')).toBeTruthy(), 4000)
  expect(screen.queryByRole('alert')).toBeNull()
})

it('says that a queen does not answer', async () => {
  reachable = false
  render(<App />)
  expect((await screen.findByRole('alert')).textContent).toContain('does not answer')
})

it('asks for the key of a queen that has one, and then shows its state', async () => {
  key = 'secret'
  render(<App />)
  const type = (text: string) => {
    fireEvent.change(screen.getByLabelText('Key of the queen'), { target: { value: text } })
    fireEvent.click(screen.getByRole('button', { name: 'Connect' }))
  }
  await screen.findByLabelText('Key of the queen')
  type('wrong')
  expect((await screen.findByRole('alert')).textContent).toBe('That is not the key of this queen.')
  type('secret')
  expect(await screen.findByText('org/repo', undefined, { timeout: 4000 })).toBeTruthy()
  expect(screen.queryByLabelText('Key of the queen')).toBeNull()
})

import { answering } from '@rbee/client/fake-answer'
import state from '@rbee/client/fixtures/queen_state.json'
import { PROTOCOL } from '@rbee/client/generated'
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import App from './App'

const MODEL = 'org/broken-GGUF:broken.gguf'

let send: (event: unknown) => void
let drop: () => void
let reachable: boolean
let protocol: number
/** The key that the queen asks for, when it does */
let key: string | null
/** What the queen answers to every request, when it refuses them */
let refusal: { error: string; message: string } | null

beforeEach(() => {
  reachable = true
  protocol = PROTOCOL
  key = null
  refusal = null
  const stored = new Map<string, string>()
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => stored.get(key) ?? null,
    setItem: (key: string, value: string) => stored.set(key, value),
  })
  vi.stubGlobal(
    'fetch',
    answering(
      async (url: string, init: RequestInit = {}) => {
        if (!reachable) throw new TypeError('Failed to fetch')
        if (refusal) return Response.json(refusal, { status: 403 })
        if (key && new Headers(init.headers).get('authorization') !== `Bearer ${key}`) {
          return Response.json({ error: 'token_required', message: '' }, { status: 401 })
        }
        if (url === `${window.location.origin}/v1/models`) return Response.json({ data: [] })
        expect(url).toBe(`${window.location.origin}/v1/state/stream`)
        return new Response(
          new ReadableStream({
            start(controller) {
              send = (event) => controller.enqueue(new TextEncoder().encode(`data: ${JSON.stringify(event)}\n\n`))
              drop = () => controller.close()
              send(state)
            },
          }),
        )
      },
      () => protocol,
    ),
  )
})
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

it('shows the machines and their workers, and drops a machine that left', async () => {
  render(<App />)
  const gpu = within(await screen.findByRole('region', { name: 'gpu' }))
  expect(await gpu.findByText('cuda0-7f3a · ready')).toBeTruthy()
  expect(gpu.getByText('3 workers · version 0.2.0')).toBeTruthy()
  expect(gpu.getByText('online')).toBeTruthy()
  const mac = within(screen.getByRole('region', { name: 'mac' }))
  expect(mac.getByText('0 workers · version 0.2.0')).toBeTruthy()
  expect(mac.getByText('http://192.168.1.6:7835 · from RBEE_HIVES')).toBeTruthy()
  send({ machines: state.machines.slice(1) })
  await vi.waitFor(() => expect(screen.queryByRole('region', { name: 'gpu' })).toBeNull())
})

it('says of a machine that is not online why, and names no workers', async () => {
  render(<App />)
  const local = within(await screen.findByRole('region', { name: 'localhost' }))
  expect(local.getByText('offline')).toBeTruthy()
  expect(local.getByText('not running')).toBeTruthy()
  const server = within(screen.getByRole('region', { name: 'server' }))
  expect(server.getByText('connecting')).toBeTruthy()
  for (const machine of [local, server]) expect(machine.queryByText(/worker/)).toBeNull()
})

it('says that the connection is lost, keeps what it knew, and recovers', async () => {
  render(<App />)
  await screen.findByText(MODEL)
  drop()
  expect((await screen.findByRole('alert')).textContent).toContain('Lost the connection to the queen')
  expect(screen.getByText(MODEL)).toBeTruthy()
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
  expect(await screen.findByText(MODEL, undefined, { timeout: 4000 })).toBeTruthy()
  expect(screen.queryByLabelText('Key of the queen')).toBeNull()
})

it('says to load the page again when the queen was updated', async () => {
  protocol = PROTOCOL + 1
  render(<App />)
  expect((await screen.findByRole('alert')).textContent).toContain('Load the page again')
})

it('says why the queen refuses this page, and shows its state when it does not any more', async () => {
  refusal = { error: 'host_not_allowed', message: 'This queen does not know the name box.vpn' }
  render(<App />)
  expect((await screen.findByRole('alert')).textContent).toContain('does not know the name box.vpn')
  expect(screen.queryByLabelText('Key of the queen')).toBeNull()
  refusal = null
  expect(await screen.findByText(MODEL, undefined, { timeout: 4000 })).toBeTruthy()
  expect(screen.queryByRole('alert')).toBeNull()
})

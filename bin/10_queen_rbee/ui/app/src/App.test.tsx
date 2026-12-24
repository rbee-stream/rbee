import { cleanup, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import App from './App'

let send: (event: unknown) => void
let drop: () => void
let reachable: boolean

beforeEach(() => {
  reachable = true
  vi.stubGlobal('fetch', async (url: string) => {
    expect(url).toBe(`${window.location.origin}/v1/heartbeats/stream`)
    if (!reachable) throw new TypeError('Failed to fetch')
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

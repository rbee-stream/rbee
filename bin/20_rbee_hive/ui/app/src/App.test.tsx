import capabilities from '@rbee/client/fixtures/v0.2/capabilities.json'
import heartbeats from '@rbee/client/fixtures/v0.1.1/heartbeats.json'
import modelList from '@rbee/client/fixtures/v0.2/model_list.json'
import installed from '@rbee/client/fixtures/v0.2/worker_list_installed.json'
import processes from '@rbee/client/fixtures/v0.2/worker_process_list.json'
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import App from './App'

const [READY] = modelList.models
const MODEL = 'Qwen/Qwen2.5-0.5B-Instruct-GGUF:qwen2.5-0.5b-instruct-q4_k_m.gguf'
const stream = (...events: unknown[]) => events.map((event) => `data: ${JSON.stringify(event)}\n\n`).join('')
const DONE = stream({ type: 'done' })
const result = (value: unknown) => stream({ type: 'result', value }) + DONE
const failed = (message: string) => stream({ type: 'failed', code: 'internal', message })
const SPAWN_FAILED = failed('This model is not downloaded on this machine')

/** The hive behind the page: what each operation streams, and the operations it got. */
let answers: Record<string, string | Promise<string>>
let operations: Record<string, unknown>[]
let dropHeartbeats: () => void
let reachable: boolean

const sent = (name: string) => operations.filter((o) => o.operation === name)
const region = (name: string) => within(screen.getByRole('region', { name }))
const button = (name: RegExp) => screen.getByRole<HTMLButtonElement>('button', { name })

beforeEach(() => {
  operations = []
  reachable = true
  answers = {
    model_list: result({ models: [READY] }),
    worker_process_list: result(processes),
    worker_list_installed: result(installed),
  }
  vi.stubGlobal('fetch', async (url: string, init: RequestInit = {}) => {
    if (!reachable) throw new TypeError('Failed to fetch')
    const { pathname, origin } = new URL(url)
    expect(origin).toBe(window.location.origin)
    if (pathname === '/v1/capabilities') return Response.json(capabilities)
    if (pathname === '/v1/heartbeats/stream') {
      return new Response(
        new ReadableStream({
          start(controller) {
            controller.enqueue(new TextEncoder().encode(heartbeats.stream.join('\n')))
            dropHeartbeats = () => controller.close()
          },
        }),
      )
    }
    if (pathname === '/v1/jobs') {
      operations.push(JSON.parse(String(init.body)))
      return Response.json({ job_id: String(operations.length - 1) })
    }
    const job = operations[Number(pathname.split('/')[3])]
    return new Response((await answers[String(job?.operation)]) ?? DONE)
  })
})
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

it('shows the devices, models, workers and installed workers of the hive', async () => {
  render(<App />)
  expect(await screen.findByText('Hive: workstation')).toBeTruthy()
  expect(await region('Devices').findByText('GPU-0 · 24 GB GPU memory')).toBeTruthy()
  expect(await region('Models').findByText('0.40 GB')).toBeTruthy()
  expect(await region('Workers').findByText('worker-cuda-8080 · process 76')).toBeTruthy()
  expect(await region('Installed workers').findByText('llm-worker-rbee-cuda-0.2.0-linux')).toBeTruthy()
})

it('shows why a worker did not start, after one request', async () => {
  let fail = () => {}
  answers.worker_spawn = new Promise((resolve) => {
    fail = () => resolve(SPAWN_FAILED)
  })
  render(<App />)
  await vi.waitFor(() => expect(button(/^Start a worker/).disabled).toBe(false))
  fireEvent.click(button(/^Start a worker/))
  await vi.waitFor(() => expect(button(/^Start a worker/).disabled).toBe(true))
  fail()
  expect((await region('Models').findByRole('alert')).textContent).toContain('is not downloaded on this machine')
  await vi.waitFor(() => expect(button(/^Start a worker/).disabled).toBe(false))
  expect(sent('worker_spawn')).toEqual([{ operation: 'worker_spawn', hive_id: 'localhost', model: MODEL }])
})

it('shows the error of the last change of a model only', async () => {
  answers.worker_spawn = SPAWN_FAILED
  let fail = () => {}
  answers.model_delete = new Promise((resolve) => {
    fail = () => resolve(failed('The file is in use'))
  })
  render(<App />)
  await vi.waitFor(() => expect(button(/^Start a worker/).disabled).toBe(false))
  fireEvent.click(button(/^Start a worker/))
  expect((await region('Models').findByRole('alert')).textContent).toContain('is not downloaded on this machine')
  await vi.waitFor(() => expect(button(/^Delete/).disabled).toBe(false))
  fireEvent.click(button(/^Delete/))
  await vi.waitFor(() => expect(region('Models').queryByRole('alert')).toBeNull())
  fail()
  expect((await region('Models').findByRole('alert')).textContent).toContain('The file is in use')

  fireEvent.click(button(/^Start a worker/))
  await vi.waitFor(() =>
    expect(region('Models').getByRole('alert').textContent).toContain('is not downloaded on this machine'),
  )
})

it('reads the models again after one is deleted', async () => {
  render(<App />)
  fireEvent.click(await screen.findByRole('button', { name: `Delete ${MODEL}` }))
  answers.model_list = result({ models: [] })
  expect(await screen.findByText(/^No models yet/)).toBeTruthy()
  expect(sent('model_delete')).toEqual([{ operation: 'model_delete', hive_id: 'localhost', id: MODEL }])
})

it('stops a worker', async () => {
  render(<App />)
  fireEvent.click(await screen.findByRole('button', { name: 'Stop worker-cuda-8080' }))
  answers.worker_process_list = result({ workers: [] })
  expect(await screen.findByText(/^No worker is running/)).toBeTruthy()
  expect(sent('worker_process_delete')).toMatchObject([{ pid: 76 }])
})

it('downloads the model that is typed in', async () => {
  render(<App />)
  fireEvent.change(screen.getByLabelText('Download from Hugging Face'), { target: { value: ' org/repo:a.gguf ' } })
  await region('Models').findByText(MODEL)
  expect(sent('model_list')).toHaveLength(1)
  fireEvent.click(button(/^Download$/))
  await vi.waitFor(() => expect(sent('model_list')).toHaveLength(2))
  expect(sent('model_download')).toEqual([
    { operation: 'model_download', hive_id: 'localhost', model: 'org/repo:a.gguf' },
  ])
})

it('says that the connection is lost and keeps the lists', async () => {
  render(<App />)
  expect(await screen.findByText('Connected')).toBeTruthy()
  await region('Models').findByText(MODEL)
  reachable = false
  dropHeartbeats()
  expect((await screen.findByRole('alert')).textContent).toContain('Lost the connection to this hive')
  expect(region('Models').getByText(MODEL)).toBeTruthy()
})

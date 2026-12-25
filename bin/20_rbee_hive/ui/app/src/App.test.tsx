import { answering } from '@rbee/client/fake-answer'
import capabilities from '@rbee/client/fixtures/capabilities.json'
import hiveState from '@rbee/client/fixtures/hive_state.json'
import modelList from '@rbee/client/fixtures/model_list.json'
import installed from '@rbee/client/fixtures/worker_list_installed.json'
import { PROTOCOL } from '@rbee/client/generated'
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
let send: (state: unknown) => void
let drop: () => void
let reachable: boolean
let protocol: number
/** The token that the hive asks for, when it does */
let token: string | null

const sent = (name: string) => operations.filter((o) => o.operation === name)
const region = (name: string) => within(screen.getByRole('region', { name }))
const button = (name: RegExp) => screen.getByRole<HTMLButtonElement>('button', { name })

beforeEach(() => {
  operations = []
  reachable = true
  protocol = PROTOCOL
  token = null
  const stored = new Map<string, string>()
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => stored.get(key) ?? null,
    setItem: (key: string, value: string) => stored.set(key, value),
  })
  answers = {
    model_list: result({ models: [READY] }),
    worker_list_installed: result(installed),
  }
  vi.stubGlobal(
    'fetch',
    answering(
      async (url: string, init: RequestInit = {}) => {
        if (!reachable) throw new TypeError('Failed to fetch')
        const { pathname, origin } = new URL(url)
        expect(origin).toBe(window.location.origin)
        if (pathname === '/v1/pair') {
          if (JSON.parse(String(init.body)).code !== 'JX6H-3KY4') {
            return Response.json({ error: 'invalid_code' }, { status: 401 })
          }
          token = 'rbee_1'
          return Response.json({ token })
        }
        if (token && new Headers(init.headers).get('authorization') !== `Bearer ${token}`) {
          return Response.json({ error: 'token_required', message: '' }, { status: 401 })
        }
        if (pathname === '/v1/capabilities') return Response.json(capabilities)
        if (pathname === '/v1/state/stream') {
          return new Response(
            new ReadableStream({
              start(controller) {
                send = (state) => controller.enqueue(new TextEncoder().encode(stream(state)))
                drop = () => controller.close()
                send(hiveState)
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
      },
      () => protocol,
    ),
  )
})
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

it('shows the devices, models, workers and installed workers of the hive', async () => {
  render(<App />)
  expect(await region('Devices').findByText('GPU-0 · 24 GB GPU memory')).toBeTruthy()
  expect(await region('Models').findByText('0.40 GB · used by cuda0-7f3a')).toBeTruthy()
  expect(await region('Workers').findByText('cuda0-7f3a · ready')).toBeTruthy()
  expect(region('Workers').getByRole('alert').textContent).toContain('Error: The model is broken')
  expect(await region('Installed workers').findByText('Worker for cuda')).toBeTruthy()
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
  expect(sent('worker_spawn')).toEqual([{ operation: 'worker_spawn', model: MODEL }])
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
  expect(sent('model_delete')).toEqual([{ operation: 'model_delete', id: MODEL }])
})

it('stops a worker', async () => {
  render(<App />)
  fireEvent.click(await screen.findByRole('button', { name: 'Stop cpu0-91c4' }))
  await vi.waitFor(() => expect(sent('worker_stop')).toMatchObject([{ worker_id: 'cpu0-91c4' }]))
  send({ ...hiveState, workers: [] })
  expect(await screen.findByText(/^No worker is running/)).toBeTruthy()
})

it('downloads the model that is typed in', async () => {
  render(<App />)
  fireEvent.change(screen.getByLabelText('Download from Hugging Face'), { target: { value: ' org/repo:a.gguf ' } })
  await region('Models').findByText(MODEL)
  expect(sent('model_list')).toHaveLength(1)
  fireEvent.click(button(/^Download$/))
  await vi.waitFor(() => expect(sent('model_list')).toHaveLength(2))
  expect(sent('model_download')).toEqual([{ operation: 'model_download', model: 'org/repo:a.gguf' }])
})

it('says that the connection is lost and keeps the lists', async () => {
  render(<App />)
  expect(await screen.findByText('Connected')).toBeTruthy()
  await region('Models').findByText(MODEL)
  reachable = false
  drop()
  expect(await screen.findByText(/^Lost the connection to this hive/)).toBeTruthy()
  expect(region('Models').getByText(MODEL)).toBeTruthy()
})

it('pairs with a hive that asks for a token, and then shows it', async () => {
  token = 'not known here'
  window.localStorage.setItem('rbee.hiveTokens.v1', JSON.stringify({ [window.location.origin]: 'revoked' }))
  render(<App />)
  const type = (code: string) => {
    fireEvent.change(screen.getByLabelText('Pairing code'), { target: { value: code } })
    fireEvent.click(button(/^Pair$/))
  }
  await screen.findByLabelText('Pairing code')
  expect(screen.queryByRole('region', { name: 'Models' })).toBeNull()
  type('AAAA-AAAA')
  expect((await screen.findByRole('alert')).textContent).toContain('pairing code is wrong')
  await vi.waitFor(() => expect(button(/^Pair$/).disabled).toBe(false))
  type('JX6H-3KY4')
  expect(await screen.findByText('Connected', undefined, { timeout: 4000 })).toBeTruthy()
  expect(await region('Models').findByText(MODEL)).toBeTruthy()
  expect(screen.queryByLabelText('Pairing code')).toBeNull()
})

it('says to load the page again when the hive was updated', async () => {
  protocol = PROTOCOL + 1
  render(<App />)
  expect((await screen.findByRole('alert')).textContent).toContain('Load the page again')
})

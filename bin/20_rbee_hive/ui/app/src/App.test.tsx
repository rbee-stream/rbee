import { answering } from '@rbee/client/fake-answer'
import hiveState from '@rbee/client/fixtures/hive_state.json'
import { PROTOCOL } from '@rbee/client/generated'
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import App from './App'

const MODEL = 'Qwen/Qwen2.5-0.5B-Instruct-GGUF:qwen2.5-0.5b-instruct-q4_k_m.gguf'
const stream = (...events: unknown[]) => events.map((event) => `data: ${JSON.stringify(event)}\n\n`).join('')
const DONE = stream({ type: 'done' })
const failed = (message: string) => stream({ type: 'failed', code: 'internal', message })
const SPAWN_FAILED = failed('This model is not downloaded on this machine')

/** The hive behind the page: what each operation streams, and the operations it got. */
let answers: Record<string, string | Promise<string>>
let operations: Record<string, unknown>[]
/** The paths of all requests */
let asked: string[]
/** The paths of the jobs that were cancelled */
let cancelled: string[]
let send: (state: unknown) => void
let drop: () => void
let reachable: boolean
let protocol: number
/** The token that the hive asks for, when it does */
let token: string | null
/** What the hive answers to every request, when it refuses them */
let refusal: { error: string; message: string } | null

const sent = (name: string) => operations.filter((o) => o.operation === name)
const region = (name: string) => within(screen.getByRole('region', { name }))
const button = (name: RegExp) => screen.getByRole<HTMLButtonElement>('button', { name })

beforeEach(() => {
  operations = []
  asked = []
  cancelled = []
  reachable = true
  protocol = PROTOCOL
  token = null
  refusal = null
  const stored = new Map<string, string>()
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => stored.get(key) ?? null,
    setItem: (key: string, value: string) => stored.set(key, value),
  })
  answers = {}
  vi.stubGlobal(
    'fetch',
    answering(
      async (url: string, init: RequestInit = {}) => {
        if (!reachable) throw new TypeError('Failed to fetch')
        const { pathname, origin } = new URL(url)
        expect(origin).toBe(window.location.origin)
        asked.push(pathname)
        if (pathname === '/v1/pair') {
          if (JSON.parse(String(init.body)).code !== 'JX6H-3KY4') {
            return Response.json({ error: 'invalid_code' }, { status: 401 })
          }
          token = 'rbee_1'
          return Response.json({ token })
        }
        if (refusal) return Response.json(refusal, { status: 403 })
        if (token && new Headers(init.headers).get('authorization') !== `Bearer ${token}`) {
          return Response.json({ error: 'token_required', message: '' }, { status: 401 })
        }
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
        if (init.method === 'DELETE') {
          cancelled.push(pathname)
          return Response.json({ state: 'cancelling' }, { status: 202 })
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

it('deletes a model', async () => {
  render(<App />)
  fireEvent.click(await screen.findByRole('button', { name: `Delete ${MODEL}` }))
  await vi.waitFor(() => expect(sent('model_delete')).toEqual([{ operation: 'model_delete', id: MODEL }]))
})

it('follows what others do with the hive, and asks for nothing else', async () => {
  render(<App />)
  expect(await region('Models').findByText('Downloading 43%')).toBeTruthy()
  const [ready, downloading] = hiveState.models
  send({
    devices: [{ ...hiveState.devices[0], name: 'New card' }],
    models: [
      { ...ready, used_by: [] },
      { ...downloading, percent: 80 },
    ],
    workers: [],
    installed: [],
  })
  expect(await region('Models').findByText('Downloading 80%')).toBeTruthy()
  expect(region('Models').getByText('0.40 GB')).toBeTruthy()
  expect(region('Devices').getByText('New card')).toBeTruthy()
  expect(region('Workers').getByText(/^No worker is running/)).toBeTruthy()
  expect(region('Installed workers').getByText(/^None yet/)).toBeTruthy()
  send({ ...hiveState, models: [] })
  expect(await screen.findByText(/^No models yet/)).toBeTruthy()
  expect(asked).toEqual(['/v1/state/stream'])
})

it('goes on with a download that stopped, says why it failed, and deletes the part', async () => {
  let fail = () => {}
  answers.model_download = new Promise((resolve) => {
    fail = () => resolve(failed('The disk is full'))
  })
  render(<App />)
  await region('Models').findByText(MODEL)
  const [ready] = hiveState.models
  const part = { ...ready, used_by: [], size: 40e9, percent: 87.5 }
  const tell = (state: string) => send({ ...hiveState, models: [{ ...part, state }] })
  tell('partial')
  expect(await region('Models').findByText('Stopped at 88% of 40.00 GB')).toBeTruthy()
  expect(screen.queryByRole('button', { name: /^Start a worker/ })).toBeNull()
  fireEvent.click(button(/^Go on/))
  await vi.waitFor(() => expect(sent('model_download')).toEqual([{ operation: 'model_download', model: MODEL }]))
  tell('downloading')
  expect(await region('Models').findByText('Downloading 88%')).toBeTruthy()
  fail()
  tell('partial')
  expect((await region('Models').findByRole('alert')).textContent).toBe('The disk is full')
  fireEvent.click(button(/^Delete/))
  await vi.waitFor(() => expect(sent('model_delete')).toEqual([{ operation: 'model_delete', id: MODEL }]))
})

it('says why no worker runs on a device', async () => {
  render(<App />)
  await region('Devices').findByText('GPU-0 · 24 GB GPU memory')
  expect(region('Devices').queryByText(/^No worker/)).toBeNull()
  const [gpu, cpu] = hiveState.devices
  send({ ...hiveState, devices: [{ ...gpu, obstacle: 'no cuda worker is released for linux aarch64' }, cpu] })
  expect(
    await region('Devices').findByText('No worker runs on it: no cuda worker is released for linux aarch64'),
  ).toBeTruthy()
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
  fireEvent.click(button(/^Download$/))
  await vi.waitFor(() =>
    expect(sent('model_download')).toEqual([{ operation: 'model_download', model: 'org/repo:a.gguf' }]),
  )
})

it('cancels the download of the form only when Cancel is pressed', async () => {
  let end = (_: string) => {}
  answers.model_download = new Promise((resolve) => {
    end = resolve
  })
  render(<App />)
  fireEvent.change(screen.getByLabelText('Download from Hugging Face'), { target: { value: 'org/repo' } })
  fireEvent.click(button(/^Download$/))
  const form = within(screen.getByLabelText('Download from Hugging Face').closest('form') as HTMLElement)
  const cancel = await form.findByRole('button', { name: 'Cancel' })
  expect(cancelled).toEqual([])
  fireEvent.click(cancel)
  await vi.waitFor(() => expect(cancelled).toEqual(['/v1/jobs/0']))
  end(stream({ type: 'cancelled' }))
  await vi.waitFor(() => expect(form.queryByRole('button', { name: 'Cancel' })).toBeNull())
  expect(form.queryByRole('alert')).toBeNull()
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
  expect(screen.getByText('rbee hive pair-code')).toBeTruthy()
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

it('says why the hive refuses this page', async () => {
  refusal = { error: 'host_not_allowed', message: 'This hive does not know the name box.vpn' }
  render(<App />)
  expect((await screen.findByRole('alert')).textContent).toContain('does not know the name box.vpn')
  expect(screen.queryByLabelText('Pairing code')).toBeNull()
})

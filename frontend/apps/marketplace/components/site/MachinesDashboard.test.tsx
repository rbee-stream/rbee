// @vitest-environment jsdom

import refusals from '@rbee/client/fixtures/refusals.json'
import { PROTOCOL } from '@rbee/client/generated'
import { act, cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { type FakeHive, fakeHives, refuse, STATE } from '@/testing'
import { MachinesDashboard } from './MachinesDashboard'
import { SiteNav } from './SiteNav'

vi.mock('next/navigation', () => ({ usePathname: () => '/machines' }))

const TOKENS = 'rbee.hiveTokens.v1'
const [READY, DOWNLOADING] = STATE.models
const FREE = [READY, DOWNLOADING].flatMap((model) => (model ? [{ ...model, used_by: [] }] : []))

let gpu: FakeHive
beforeEach(() => {
  ;({ gpu } = fakeHives('gpu'))
  gpu.state = { ...STATE, models: FREE, workers: [] }
  gpu.token = 'rbee_t'
  window.localStorage.setItem(TOKENS, JSON.stringify({ 'http://gpu:7835': 'rbee_t' }))
})
afterEach(() => {
  cleanup()
  delete (window as { statsfor?: unknown }).statsfor
  vi.unstubAllGlobals()
})

const row = async (name: string) => {
  const label = await screen.findByText(name)
  return within(label.parentElement?.parentElement as HTMLElement)
}
const readyRow = () => row('Qwen2.5-0.5B-Instruct-GGUF')
const setVisibility = (state: string) => {
  vi.spyOn(document, 'visibilityState', 'get').mockReturnValue(state as DocumentVisibilityState)
  act(() => void document.dispatchEvent(new Event('visibilitychange')))
}

it('shows the size of a ready model, starts it, and says that it runs as long as it does', async () => {
  render(<MachinesDashboard />)
  const ready = await readyRow()
  expect(ready.getByText(/398 MB/)).toBeTruthy()
  fireEvent.click(ready.getByRole('button', { name: /^Start/ }))
  await vi.waitFor(() => expect(gpu.requests).toContain('GET /v1/jobs/worker_spawn/stream'))
  expect(gpu.operations).toEqual([{ operation: 'worker_spawn', model: READY?.id }])
  gpu.job('worker_spawn', { type: 'done' })
  gpu.tell({ workers: STATE.workers })
  expect(await ready.findByText('Running')).toBeTruthy()
  expect(ready.queryByRole('button')).toBeNull()

  // Stopped from another place
  gpu.tell({ workers: [] })
  expect(await ready.findByRole('button', { name: /^Start/ })).toBeTruthy()
  expect(ready.queryByText('Running')).toBeNull()
})

it('shows a model that was running already', async () => {
  gpu.state = STATE
  render(<MachinesDashboard />)
  expect(await (await readyRow()).findByText('Running')).toBeTruthy()
})

it('keeps the Start button beside the reason of a failed start', async () => {
  render(<MachinesDashboard />)
  const ready = await readyRow()
  const start = () => ready.getByRole<HTMLButtonElement>('button', { name: /^Start/ })
  fireEvent.click(start())
  await vi.waitFor(() => expect(gpu.requests).toContain('GET /v1/jobs/worker_spawn/stream'))
  expect(start().disabled).toBe(true)
  gpu.job('worker_spawn', { type: 'failed', code: 'internal', message: 'memory is full' })
  expect((await ready.findByRole('alert')).textContent).toBe('memory is full')
  expect(start().disabled).toBe(false)
  fireEvent.click(start())
  expect(ready.queryByRole('alert')).toBeNull()
  await vi.waitFor(() => expect(gpu.operations).toHaveLength(2))
})

it.each([
  ['done', { type: 'done' }, 'worker_spawn_done', undefined],
  ['failed', { type: 'failed', code: 'internal', message: 'memory is full' }, 'worker_spawn_fail', 'memory is full'],
  ['cancelled', { type: 'cancelled' }, 'worker_spawn_fail', 'It was stopped on the machine.'],
])('counts a start that ends as %s, and says why there is no worker', async (_, event, counted, message) => {
  render(<MachinesDashboard />)
  const ready = await readyRow()
  const start = ready.getByRole<HTMLButtonElement>('button', { name: /^Start/ })
  fireEvent.click(start)
  await vi.waitFor(() => expect(gpu.requests).toContain('GET /v1/jobs/worker_spawn/stream'))
  gpu.job('worker_spawn', event)
  await vi.waitFor(() => expect(start.disabled).toBe(false))
  expect(ready.queryByRole('alert')?.textContent).toBe(message)
  const { statsfor } = window as unknown as { statsfor: { q: unknown[][] } }
  expect(statsfor.q.map(([name]) => name)).toEqual(['worker_spawn_start', counted])
})

it('says that the machine did not answer the request for a start', async () => {
  gpu.answers['POST /v1/jobs'] = () => {
    throw new TypeError('Failed to fetch')
  }
  render(<MachinesDashboard />)
  const ready = await readyRow()
  fireEvent.click(ready.getByRole('button', { name: /^Start/ }))
  expect((await ready.findByRole('alert')).textContent).toBe('The machine did not answer.')
})

it('forgets why a start failed once the worker was started from another place', async () => {
  render(<MachinesDashboard />)
  const ready = await readyRow()
  fireEvent.click(ready.getByRole('button', { name: /^Start/ }))
  await vi.waitFor(() => expect(gpu.requests).toContain('GET /v1/jobs/worker_spawn/stream'))
  gpu.job('worker_spawn', { type: 'failed', code: 'internal', message: 'memory is full' })
  await ready.findByRole('alert')
  gpu.tell({ workers: STATE.workers })
  await ready.findByText('Running')
  gpu.tell({ workers: [] })
  expect(await ready.findByRole('button', { name: /^Start/ })).toBeTruthy()
  expect(ready.queryByRole('alert')).toBeNull()
})

it('does not call a start failed whose stream was lost', async () => {
  render(<MachinesDashboard />)
  const ready = await readyRow()
  const start = ready.getByRole<HTMLButtonElement>('button', { name: /^Start/ })
  fireEvent.click(start)
  await vi.waitFor(() => expect(gpu.requests).toContain('GET /v1/jobs/worker_spawn/stream'))
  gpu.dropJobs()
  await vi.waitFor(() => expect(start.disabled).toBe(false))
  expect(ready.queryByRole('alert')).toBeNull()
})

it('says why a worker that ran has failed', async () => {
  render(<MachinesDashboard />)
  const ready = await readyRow()
  const [worker] = STATE.workers
  if (!worker) throw new Error('the recorded hive has a worker')
  gpu.tell({ workers: [{ ...worker, state: 'failed', reason: 'It ended with signal 9' }] })
  expect((await ready.findByRole('alert')).textContent).toBe('It ended with signal 9')
  expect(ready.getByRole('button', { name: /^Start/ })).toBeTruthy()
})

it('shows the percentage of a downloading model, with Cancel instead of Start', async () => {
  render(<MachinesDashboard />)
  const downloading = await row('Llama-3.2-3B-Instruct-GGUF')
  expect(downloading.getByText('Downloading 43%')).toBeTruthy()
  expect(downloading.queryByRole('button', { name: /^Start/ })).toBeNull()
  gpu.tell({ models: FREE.map((model) => ({ ...model, percent: 80 })) })
  expect(await downloading.findByText('Downloading 80%')).toBeTruthy()
  fireEvent.click(downloading.getByRole('button', { name: /^Cancel/ }))
  await vi.waitFor(() => expect(gpu.requests).toContain('DELETE /v1/jobs/job-8a1d3b4e-2f50-4c0b-8b57-0d6f5b2f9a10'))
})

it('goes on with a stopped download on its own machine, and says why it stopped again', async () => {
  const { other, gpu } = fakeHives('other', 'gpu')
  const partial = FREE.slice(1).map((model) => ({ ...model, state: 'partial' as const, percent: 42.5, job_id: null }))
  other.state = { ...STATE, models: [], workers: [] }
  gpu.state = { ...STATE, models: partial, workers: [] }
  render(<MachinesDashboard />)
  const stopped = await row('Llama-3.2-3B-Instruct-GGUF')
  expect(stopped.getByText('Stopped at 43%')).toBeTruthy()
  expect(stopped.queryByRole('button', { name: /^Start/ })).toBeNull()
  const goOn = () => stopped.getByRole<HTMLButtonElement>('button', { name: /^Go on/ })
  fireEvent.click(goOn())
  expect(goOn().disabled).toBe(true)
  await vi.waitFor(() => expect(gpu.requests).toContain('GET /v1/jobs/model_download/stream'))
  expect(gpu.operations).toEqual([{ operation: 'model_download', model: DOWNLOADING?.id }])
  expect(other.operations).toEqual([])

  gpu.tell({ models: partial.map((model) => ({ ...model, state: 'downloading', job_id: 'model_download' })) })
  expect(await stopped.findByRole('button', { name: /^Cancel/ })).toBeTruthy()
  gpu.tell({ models: partial })
  gpu.job('model_download', { type: 'failed', code: 'internal', message: 'the disk is full' })
  expect((await stopped.findByRole('alert')).textContent).toBe('the disk is full')
  expect(goOn().disabled).toBe(false)
})

it('counts a download that went on as done, also when the machine has the model before the job ends', async () => {
  const partial = FREE.slice(1).map((model) => ({ ...model, state: 'partial' as const, percent: 42.5, job_id: null }))
  gpu.state = { ...gpu.state, models: partial }
  render(<MachinesDashboard />)
  const stopped = await row('Llama-3.2-3B-Instruct-GGUF')
  fireEvent.click(stopped.getByRole('button', { name: /^Go on/ }))
  await vi.waitFor(() => expect(gpu.requests).toContain('GET /v1/jobs/model_download/stream'))
  gpu.tell({ models: partial.map((model) => ({ ...model, state: 'ready', percent: null })) })
  await stopped.findByRole('button', { name: /^Start/ })
  gpu.job('model_download', { type: 'done' })
  const { statsfor } = window as unknown as { statsfor: { q: unknown[][] } }
  await vi.waitFor(() =>
    expect(statsfor.q.map(([name]) => name)).toEqual(['model_download_start', 'model_download_done']),
  )
})

it('says which side to update when a machine speaks another protocol, and offers nothing there', async () => {
  gpu.protocol = PROTOCOL + 1
  render(<MachinesDashboard />)
  expect(await screen.findByText(/newer than this page/)).toBeTruthy()
  expect(screen.queryByText('Models on this machine')).toBeNull()
})

it('says what to do when the machine refuses this website', async () => {
  gpu.answers['GET /v1/state/stream'] = () => refuse(refusals.origin_not_allowed)
  render(<MachinesDashboard />)
  expect(await screen.findByText('RBEE_ALLOWED_ORIGINS')).toBeTruthy()
})

it('tells the command that starts a hive for good when a machine is offline', async () => {
  gpu.online = false
  render(<MachinesDashboard />)
  expect(await screen.findByText('Offline')).toBeTruthy()
  expect(screen.getByText('rbee hive start')).toBeTruthy()
})

it('counts a machine that needs pairing as not online, everywhere, until it is paired', async () => {
  gpu.token = 'another'
  render(
    <>
      <SiteNav />
      <MachinesDashboard />
    </>,
  )
  expect(await screen.findByText('Needs pairing')).toBeTruthy()
  expect(screen.getByText(/no longer recognises this browser/)).toBeTruthy()
  expect(screen.getByRole('link', { name: '0 of 1 machine online' })).toBeTruthy()
  expect(screen.getByText('Machines online').parentElement?.textContent).toBe('Machines online0 of 1')

  fireEvent.change(screen.getByPlaceholderText('XXXX-XXXX'), { target: { value: 'JX6H-3KY4' } })
  fireEvent.click(screen.getByRole('button', { name: 'Pair' }))
  // At once, and not after the pause between two tries
  expect(await screen.findByRole('link', { name: '1 of 1 machine online' }, { timeout: 500 })).toBeTruthy()
  expect(screen.getByText('Machines online').parentElement?.textContent).toBe('Machines online1 of 1')
})

it('follows a machine once for all that shows it, and not in the background', async () => {
  render(
    <>
      <SiteNav />
      <MachinesDashboard />
    </>,
  )
  await readyRow()
  expect(gpu.requests).toEqual(['GET /v1/state/stream'])

  setVisibility('hidden')
  await vi.waitFor(() => expect(gpu.followers).toBe(0))
  // What was known stays on screen.
  expect(await readyRow()).toBeTruthy()
  gpu.state = { ...gpu.state, models: [] }
  setVisibility('visible')
  expect(await screen.findByText(/None yet/)).toBeTruthy()
  expect(gpu.followers).toBe(1)
  cleanup()
  await vi.waitFor(() => expect(gpu.followers).toBe(0))
  vi.restoreAllMocks()
})

it('keeps a machine that could not end the pairing, and removes it at the next try', async () => {
  vi.stubGlobal('confirm', () => true)
  gpu.answers['DELETE /v1/pair'] = () =>
    Response.json({ error: 'internal', message: 'The hive could not save this.' }, { status: 500 })
  render(<MachinesDashboard />)
  const remove = () => fireEvent.click(screen.getByRole('button', { name: 'Remove' }))
  await readyRow()
  remove()
  expect((await screen.findByRole('alert')).textContent).toContain('The hive could not save this.')
  expect(screen.getByText('gpu')).toBeTruthy()
  expect(window.localStorage.getItem(TOKENS)).toContain('rbee_t')

  gpu.answers = {}
  remove()
  expect(await screen.findByText('No machines yet')).toBeTruthy()
  expect(window.localStorage.getItem(TOKENS)).toBe('{}')
  expect(gpu.followers).toBe(0)
})

// @vitest-environment jsdom

import capabilities from '@rbee/client/fixtures/capabilities.json'
import refusals from '@rbee/client/fixtures/refusals.json'
import { type Device, type ModelInfo, PROTOCOL, type WorkerInfo } from '@rbee/client/generated'
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import recorded from '@/lib/fixtures/huggingface.json'
import { type GgufFiles, ggufFilesOf } from '@/lib/gguf'
import type { HuggingFaceModel } from '@/lib/huggingface'
import { reconnect } from '@/lib/useMachines'
import { type FakeHive, fakeHives, refuse, STATE } from '@/testing'
import { InstallPanel } from './InstallPanel'

const FILE = 'gguf/model-Q4_K_M.gguf'
const ID = `a/b:${FILE}`
const FILES = ggufFilesOf([
  { path: FILE, size: 4e9 },
  { path: 'model-Q2_K.gguf', size: 2e9 },
])
const MODEL: HuggingFaceModel = {
  id: 'a/b',
  author: 'a',
  repo: 'b',
  url: 'https://huggingface.co/a/b',
  downloads: 0,
  likes: 0,
  tags: [],
  gated: false,
  adult: false,
  architecture: 'llama',
}
const READY: ModelInfo = { id: ID, name: 'b', size: 4e9, state: 'ready', used_by: [] }
const DOWNLOADING: ModelInfo = { ...READY, state: 'downloading', percent: 12.4, job_id: 'model_download' }
const WORKER: WorkerInfo = {
  id: 'cuda0-1',
  kind: 'llm',
  backend: 'cuda',
  device: 0,
  model: ID,
  state: 'ready',
  asleep: false,
  active: 0,
}
const DEVICES = capabilities.devices as Device[]

let one: FakeHive
let two: FakeHive
beforeEach(() => {
  ;({ one, two } = fakeHives('one', 'two'))
  for (const hive of [one, two]) hive.state = { ...STATE, models: [], workers: [] }
})
afterEach(() => {
  cleanup()
  delete (window as { statsfor?: unknown }).statsfor
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

const show = (model: Partial<HuggingFaceModel> = {}, files: GgufFiles | null = FILES) =>
  render(<InstallPanel model={{ ...MODEL, ...model }} files={files} />)
const button = (name: string | RegExp) => screen.findByRole('button', { name })
const cancels = (hive: FakeHive) => hive.requests.filter((name) => name.startsWith('DELETE'))
/** Until what the hives sent has been read */
const settle = () => act(() => new Promise((resolve) => setTimeout(resolve, 20)))

/** Presses Install, and waits until the page follows the download. */
async function install(hive: FakeHive, name = 'one') {
  fireEvent.click(await button(`Install on ${name}`))
  await vi.waitFor(() => expect(hive.requests).toContain('GET /v1/jobs/model_download/stream'))
  hive.tell({ models: [DOWNLOADING] })
}
/** The machine answers again, and the page does not wait for its next try. */
function goOnline(hive: FakeHive, name = 'one') {
  hive.online = true
  act(() => reconnect(`http://${name}:7835`))
}
const failures = () => {
  const { statsfor } = window as unknown as { statsfor?: { q: unknown[][] } }
  return (statsfor?.q ?? []).filter(([name]) => String(name).endsWith('_fail'))
}
async function finish(hive: FakeHive) {
  hive.job('model_download', { type: 'done' })
  hive.tell({ models: [READY] })
}

it('downloads the file with its folder, and starts it only when asked', async () => {
  show()
  await install(one)
  one.job('model_download', { type: 'progress', message: 'Downloading', percent: 12.4 })
  expect(await screen.findByText('Downloading (12%)')).toBeTruthy()
  await finish(one)
  const start = await button('Start it')
  expect(one.operations).toEqual([{ operation: 'model_download', model: ID }])
  fireEvent.click(start)
  await screen.findByText(/Starting on one/)
  // No worker or backend is named: that is the choice of the hive.
  expect(one.operations[1]).toEqual({ operation: 'worker_spawn', model: ID })
  one.job('worker_spawn', { type: 'done' })
  one.tell({ workers: [WORKER] })
  await screen.findByText(/Running on one/)
  expect(two.operations).toEqual([])
})

it('lets the download go on when the page is left, and shows it again after that', async () => {
  const { unmount } = show()
  await install(one)
  await screen.findByText(/Downloading to one… 12%/)
  unmount()
  await settle()
  expect(cancels(one)).toEqual([])

  show()
  await screen.findByText(/Downloading to one… 12%/)
  expect(one.operations).toHaveLength(1)
  one.tell({ models: [READY] })
  expect(await button('Start it')).toBeTruthy()
  expect(cancels(one)).toEqual([])
})

it('cancels the download when Cancel is pressed, also one that somebody else started', async () => {
  show()
  await install(one)
  fireEvent.click(await button('Cancel'))
  await vi.waitFor(() => expect(cancels(one)).toEqual(['DELETE /v1/jobs/model_download']))
  one.job('model_download', { type: 'cancelled' })
  one.tell({ models: [] })
  expect(await button('Install on one')).toBeTruthy()
  expect(screen.queryByRole('alert')).toBeNull()

  one.tell({ models: [{ ...DOWNLOADING, job_id: 'of-the-cli' }] })
  fireEvent.click(await button('Cancel'))
  await vi.waitFor(() => expect(cancels(one)).toHaveLength(2))
  expect(cancels(one)[1]).toBe('DELETE /v1/jobs/of-the-cli')
})

it('says when a download could not be cancelled', async () => {
  one.answers['DELETE /v1/jobs/model_download'] = () => new Response('no', { status: 500 })
  show()
  await install(one)
  fireEvent.click(await button('Cancel'))
  expect((await screen.findByRole('alert')).textContent).toContain('did not cancel')
  expect(await button('Cancel')).toBeTruthy()
  // It says nothing of another download.
  one.job('model_download', { type: 'done' })
  one.tell({ models: [{ ...DOWNLOADING, job_id: 'of-the-cli' }] })
  await vi.waitFor(() => expect(screen.queryByRole('alert')).toBeNull())
})

it('does not start a worker after a failed download', async () => {
  show()
  await install(one)
  one.job('model_download', { type: 'failed', code: 'internal', message: 'disk is full' })
  one.tell({ models: [] })
  expect((await screen.findByRole('alert')).textContent).toContain('disk is full')
  expect(screen.queryByRole('button', { name: 'Start it' })).toBeNull()
  expect(await button('Install on one')).toBeTruthy()
  expect(one.operations.map((o) => o.operation)).toEqual(['model_download'])
})

it('claims no progress of a machine that was lost during a download, and shows the end when it answers again', async () => {
  two.online = false
  show()
  await install(one)
  await screen.findByText(/Downloading to one… 12%/)
  one.goOffline()
  expect((await screen.findByRole('alert')).textContent).toMatch(/^Lost the connection to one\./)
  expect(screen.queryByText(/Downloading/)).toBeNull()
  expect(screen.queryByRole('button')).toBeNull()

  one.state = { ...one.state, models: [{ ...DOWNLOADING, percent: 40 }] }
  goOnline(one)
  await screen.findByText(/Downloading to one… 40%/)
  expect(await button('Cancel')).toBeTruthy()
  expect(screen.queryByRole('alert')).toBeNull()
  one.tell({ models: [READY] })
  expect(await button('Start it')).toBeTruthy()
  expect(screen.queryByRole('alert')).toBeNull()
  expect(failures()).toEqual([])
})

it('claims no progress of a machine that was lost during a start, also when another is online', async () => {
  one.state = { ...one.state, models: [READY] }
  show()
  fireEvent.click(await button('Start it'))
  await vi.waitFor(() => expect(one.requests).toContain('GET /v1/jobs/worker_spawn/stream'))
  one.tell({ workers: [{ ...WORKER, state: 'starting' }] })
  await settle()
  one.goOffline()
  expect((await screen.findByRole('alert')).textContent).toMatch(/^Lost the connection to one\./)
  expect(screen.getByRole('radio', { name: /two/ })).toBeTruthy()
  expect(screen.queryByText(/Starting/)).toBeNull()

  one.state = { ...one.state, workers: [WORKER] }
  goOnline(one)
  await screen.findByText(/Running on one/)
  expect(screen.queryByRole('alert')).toBeNull()
  one.tell({ workers: [] })
  expect(await button('Start it')).toBeTruthy()
  expect(screen.queryByRole('alert')).toBeNull()
  expect(failures()).toEqual([])
})

it('forgets why a download failed once the machine got the model from another place', async () => {
  show()
  await install(one)
  await screen.findByText(/Downloading to one… 12%/)
  one.job('model_download', { type: 'failed', code: 'internal', message: 'disk is full' })
  // The end of the job can come before the machine tells that the model is gone.
  await vi.waitFor(() => expect(failures()).toHaveLength(1))
  await settle()
  one.tell({ models: [] })
  expect((await screen.findByRole('alert')).textContent).toBe('disk is full')
  one.tell({ models: [{ ...DOWNLOADING, job_id: 'of-the-cli' }] })
  await screen.findByText(/Downloading to one… 12%/)
  // The other place cancels it, and tries again.
  one.tell({ models: [] })
  expect(await button('Install on one')).toBeTruthy()
  expect(screen.queryByRole('alert')).toBeNull()
  one.tell({ models: [READY] })
  expect(await button('Start it')).toBeTruthy()
  expect(screen.queryByRole('alert')).toBeNull()
})

it('lets a start that failed be tried again, and offers it again after the worker stopped', async () => {
  one.state = { ...one.state, models: [READY] }
  show()
  fireEvent.click(await button('Start it'))
  await vi.waitFor(() => expect(one.requests).toContain('GET /v1/jobs/worker_spawn/stream'))
  one.job('worker_spawn', { type: 'failed', code: 'internal', message: 'memory is full' })
  expect((await screen.findByRole('alert')).textContent).toContain('memory is full')
  expect(await button('Start it')).toBeTruthy()
  one.tell({ workers: [WORKER] })
  await screen.findByText(/Running on one/)
  expect(screen.queryByRole('alert')).toBeNull()
  one.tell({ workers: [] })
  expect(await button('Start it')).toBeTruthy()
  expect(screen.queryByRole('alert')).toBeNull()
})

it.each([
  ['download', 'Install on one', []],
  ['start', 'Start it', [READY]],
])(
  'says that the machine did not answer the request for a %s, until it tells that it does it',
  async (_, name, models) => {
    one.state = { ...one.state, models }
    one.answers['POST /v1/jobs'] = () => {
      throw new TypeError('Failed to fetch')
    }
    show()
    fireEvent.click(await button(name))
    expect((await screen.findByRole('alert')).textContent).toBe('The machine did not answer.')
    expect(await button(name)).toBeTruthy()
    // Nobody knows whether it did.
    expect(failures()).toEqual([])
    if (name === 'Start it') one.tell({ workers: [{ ...WORKER, state: 'starting' }] })
    else one.tell({ models: [DOWNLOADING] })
    await vi.waitFor(() => expect(screen.queryByRole('alert')).toBeNull())
    expect(screen.queryByRole('button', { name })).toBeNull()
  },
)

it('says of each machine and version what that one has', async () => {
  one.state = { ...one.state, models: [READY] }
  show()
  await button('Start it')
  fireEvent.click(screen.getByRole('radio', { name: /two/ }))
  expect(await button('Install on two')).toBeTruthy()
  expect(screen.queryByRole('button', { name: 'Start it' })).toBeNull()
  fireEvent.click(screen.getByRole('radio', { name: /one/ }))
  expect(await button('Start it')).toBeTruthy()
  fireEvent.change(screen.getByRole('combobox'), { target: { value: 'model-Q2_K.gguf' } })
  expect(screen.queryByRole('button', { name: 'Start it' })).toBeNull()
})

it('keeps the outcome on screen when machines come and go', async () => {
  one.online = false
  show()
  await install(two, 'two')
  await screen.findByText(/Downloading to two/)
  one.online = true
  expect(await screen.findByRole('radio', { name: /one/ }, { timeout: 4000 })).toBeTruthy()
  await finish(two)
  await screen.findByText(/Downloaded to two/)

  two.goOffline()
  await vi.waitFor(() => expect(screen.queryByRole('radio', { name: /two/ })).toBeNull())
  expect(screen.getByText(/Downloaded to two/)).toBeTruthy()
  // Another choice ends it.
  fireEvent.click(screen.getByRole('radio', { name: /one/ }))
  expect(screen.queryByText(/Downloaded to two/)).toBeNull()
  expect(await button('Install on one')).toBeTruthy()
})

it('keeps the version that was downloaded when the machine tells other memory', async () => {
  show()
  await install(one)
  await finish(one)
  await button('Start it')
  one.tell({ devices: [{ ...(DEVICES[1] as Device), vram_gb: 4 }] })
  expect(await screen.findByText(/Too big for one/)).toBeTruthy()
  expect((screen.getByRole('combobox') as HTMLSelectElement).value).toBe(FILE)
  expect(await button('Start it')).toBeTruthy()
})

it('says nothing of the memory of a machine that did not tell its devices', async () => {
  one.state = { ...one.state, devices: [] }
  show()
  await button('Install on one')
  const machine = screen.getByRole('radio', { name: /one/ }).parentElement
  expect(machine?.textContent).toBe('one')
  expect((screen.getByRole('combobox') as HTMLSelectElement).value).toBe(FILE)
})

it('offers to go on with the version that a machine has a part of', async () => {
  const part: ModelInfo = { ...READY, id: 'a/b:model-Q2_K.gguf', state: 'partial', percent: 87.5 }
  one.state = { ...one.state, models: [part] }
  show()
  fireEvent.click(await button('Go on with the download to one (88% is there)'))
  expect((screen.getByRole('combobox') as HTMLSelectElement).value).toBe('model-Q2_K.gguf')
  await vi.waitFor(() => expect(one.requests).toContain('GET /v1/jobs/model_download/stream'))
  expect(screen.queryByRole('button', { name: 'Start it' })).toBeNull()
})

it('gives a reason instead of a button', () => {
  const cases: [Partial<HuggingFaceModel>, GgufFiles | null, RegExp][] = [
    [{ architecture: 'gemma4' }, FILES, /architecture is gemma4/],
    [{}, ggufFilesOf(recorded.deepseek.tree), /split into parts/],
    [{}, null, /Could not load/],
    [{}, { whole: [], split: [] }, /no GGUF files/],
  ]
  for (const [model, files, reason] of cases) {
    show(model, files)
    expect(screen.getByText(reason)).toBeTruthy()
    expect(screen.queryByRole('button')).toBeNull()
    cleanup()
  }
})

it('names the versions that are not offered and the terms of a gated model', async () => {
  show({ gated: true }, ggufFilesOf(recorded.coder.tree))
  await button(/^Install on/)
  expect(screen.getByText(/Not offered: Q5_0/)).toBeTruthy()
  expect(screen.getByText(/This model is gated/)).toBeTruthy()
})

it('says when no worker runs on the GPU, and why', async () => {
  one.state = {
    ...one.state,
    devices: [{ ...(DEVICES[0] as Device), obstacle: 'its compute capability is 6.1' }, DEVICES[1] as Device],
  }
  show()
  await button(/^Install on/)
  expect(screen.getByText(/no worker runs on its NVIDIA GeForce RTX 3090.* compute capability is 6\.1/)).toBeTruthy()
})

it('orders nothing from a machine that takes no orders, and says why', async () => {
  one.protocol = PROTOCOL - 1
  two.answers['GET /v1/state/stream'] = () => refuse(refusals.origin_not_allowed)
  show()
  expect(await screen.findByText(/^one: .*too old for this page/)).toBeTruthy()
  expect(await screen.findByText(/^two: .*does not accept requests from this website/)).toBeTruthy()
  expect(screen.queryByRole('button', { name: /^Install on/ })).toBeNull()
  expect(screen.queryByText(/None of your machines are online/)).toBeNull()
})

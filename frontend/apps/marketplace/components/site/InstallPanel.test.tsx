// @vitest-environment jsdom

import { answering } from '@rbee/client/fake-answer'
import capabilities from '@rbee/client/fixtures/capabilities.json'
import { PROTOCOL } from '@rbee/client/generated'
import { act, cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import recorded from '@/lib/fixtures/huggingface.json'
import { type GgufFiles, ggufFilesOf } from '@/lib/gguf'
import type { HuggingFaceModel } from '@/lib/huggingface'
import { InstallPanel } from './InstallPanel'

const FILE = 'gguf/model-Q4_K_M.gguf'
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

/** Operations that the hives were asked for, in order */
const operations: { operation: string; model: string; host: string }[] = []
/** How the job of each operation ends */
let ends: Record<string, object>
let devices: object[]
/** Machines that do not answer */
let offline: string[]
/** Whether hives refuse to tell their devices */
let devicesFail: boolean
let protocol: number
/** Lets a download that waits for it end */
let endDownload: Promise<void> | undefined

beforeEach(() => {
  operations.length = 0
  ends = { model_download: { type: 'done' }, worker_spawn: { type: 'done' } }
  devices = capabilities.devices
  offline = []
  devicesFail = false
  protocol = PROTOCOL
  endDownload = undefined
  const machines = ['one', 'two'].map((name) => ({ id: name, name, url: `http://${name}:7835`, addedAt: '' }))
  const stored: Record<string, string> = { 'rbee.machines.v1': JSON.stringify(machines) }
  vi.stubGlobal('localStorage', { getItem: (key: string) => stored[key] ?? null })
  vi.stubGlobal(
    'fetch',
    answering(
      async (url: string, init: RequestInit = {}) => {
        const { pathname, hostname } = new URL(url)
        if (offline.includes(hostname)) throw new TypeError('no connection')
        if (pathname === '/health') return new Response('ok')
        if (pathname === '/v1/capabilities') {
          return devicesFail ? new Response('', { status: 500 }) : Response.json({ devices })
        }
        if (pathname === '/v1/jobs') {
          const body = JSON.parse(String(init.body))
          operations.push({ ...body, host: hostname })
          return Response.json({ job_id: body.operation })
        }
        await endDownload
        const end = Object.entries(ends).find(([operation]) => pathname.includes(operation))?.[1]
        return new Response(`data: ${JSON.stringify(end)}\n\n`)
      },
      () => protocol,
    ),
  )
})
afterEach(() => {
  cleanup()
  vi.useRealTimers()
  vi.unstubAllGlobals()
})

const show = (model: Partial<HuggingFaceModel> = {}, files: GgufFiles | null = FILES) =>
  render(<InstallPanel model={{ ...MODEL, ...model }} files={files} />)
const installButton = () => screen.findByRole('button', { name: /^Install on/ })

it('downloads the file with its folder, and starts it only when asked', async () => {
  show()
  fireEvent.click(await installButton())
  const start = await screen.findByRole('button', { name: 'Start it' })
  expect(operations).toEqual([{ operation: 'model_download', model: `a/b:${FILE}`, host: 'one' }])
  fireEvent.click(start)
  await screen.findByText(/Running on one/)
  // No worker or backend is named: that is the choice of the hive.
  expect(operations[1]).toEqual({ operation: 'worker_spawn', model: `a/b:${FILE}`, host: 'one' })
})

it('does not start a worker after a failed download', async () => {
  ends.model_download = { type: 'failed', code: 'internal', message: 'disk is full' }
  show()
  fireEvent.click(await installButton())
  expect((await screen.findByRole('alert')).textContent).toContain('disk is full')
  expect(screen.queryByRole('button', { name: 'Start it' })).toBeNull()
  expect(operations.map((o) => o.operation)).toEqual(['model_download'])
})

it('does not offer to start what another machine or version has', async () => {
  show()
  fireEvent.click(await installButton())
  await screen.findByRole('button', { name: 'Start it' })
  fireEvent.click(screen.getByRole('radio', { name: /two/ }))
  expect(screen.queryByRole('button', { name: 'Start it' })).toBeNull()
  fireEvent.click(screen.getByRole('radio', { name: /one/ }))
  expect(screen.getByRole('button', { name: 'Start it' })).toBeTruthy()
  fireEvent.change(screen.getByRole('combobox'), { target: { value: 'model-Q2_K.gguf' } })
  expect(screen.queryByRole('button', { name: 'Start it' })).toBeNull()
})

/** Until the machines have been asked again */
const nextPoll = () => act(() => vi.advanceTimersByTimeAsync(15_000))

it('keeps the outcome on screen when machines come and go', async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true })
  let end = () => {}
  endDownload = new Promise((resolve) => {
    end = resolve
  })
  offline = ['one']
  show()
  fireEvent.click(await screen.findByRole('button', { name: 'Install on two' }))
  await screen.findByText(/Downloading to two/)
  offline = []
  await nextPoll()
  expect(screen.getByRole('radio', { name: /one/ })).toBeTruthy()
  end()
  await screen.findByText(/Downloaded to two/)
  expect(screen.getByRole('button', { name: 'Start it' })).toBeTruthy()

  offline = ['two']
  await nextPoll()
  expect(screen.queryByRole('radio', { name: /two/ })).toBeNull()
  expect(screen.getByText(/Downloaded to two/)).toBeTruthy()
  offline = ['one', 'two']
  await nextPoll()
  expect(screen.getByText(/Downloaded to two/)).toBeTruthy()
  // Another choice ends it.
  offline = ['two']
  await nextPoll()
  fireEvent.click(screen.getByRole('radio', { name: /one/ }))
  expect(screen.queryByText(/Downloaded to two/)).toBeNull()
  expect(screen.getByRole('button', { name: 'Install on one' })).toBeTruthy()
})

it('keeps the version that was downloaded when the machine tells other memory, or none', async () => {
  vi.useFakeTimers({ shouldAdvanceTime: true })
  show()
  fireEvent.click(await installButton())
  await screen.findByRole('button', { name: 'Start it' })
  devicesFail = true
  await nextPoll()
  expect(screen.getByRole('button', { name: 'Start it' })).toBeTruthy()
  expect(screen.queryByText(/Too big/)).toBeNull()
  devicesFail = false
  devices = [{ ...capabilities.devices[1], vram_gb: 4 }]
  await nextPoll()
  expect(screen.getByText(/Too big for one/)).toBeTruthy()
  expect((screen.getByRole('combobox') as HTMLSelectElement).value).toBe(FILE)
  expect(screen.getByRole('button', { name: 'Start it' })).toBeTruthy()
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
  await installButton()
  expect(screen.getByText(/Not offered: Q5_0/)).toBeTruthy()
  expect(screen.getByText(/This model is gated/)).toBeTruthy()
})

it('says when no released worker fits the GPU', async () => {
  devices = [{ ...capabilities.devices[0], compute_capability: '6.1' }, capabilities.devices[1] as object]
  show()
  await installButton()
  expect(screen.getByText(/no released worker runs on its NVIDIA GeForce RTX 3090/)).toBeTruthy()
})

it('orders nothing from a machine that speaks another protocol, and says which side to update', async () => {
  protocol = PROTOCOL - 1
  show()
  expect(await screen.findByText(/^one: .*too old for this page/)).toBeTruthy()
  expect(screen.queryByRole('button', { name: /^Install on/ })).toBeNull()
  expect(screen.queryByText(/None of your machines are online/)).toBeNull()
})

// @vitest-environment jsdom

import { answering } from '@rbee/client/fake-answer'
import capabilities from '@rbee/client/fixtures/capabilities.json'
import modelList from '@rbee/client/fixtures/model_list.json'
import { PROTOCOL } from '@rbee/client/generated'
import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { MachinesDashboard } from './MachinesDashboard'

const requests: { name: string; body: unknown }[] = []

let protocol: number
let unpaired: () => Response

beforeEach(() => {
  protocol = PROTOCOL
  requests.length = 0
  const machines = [{ id: 'm', name: 'gpu', url: 'http://gpu:7835', addedAt: '2026-12-24T00:00:00Z' }]
  // Not jsdom's own: newer Node versions put an unusable localStorage in front of it.
  const stored: Record<string, string> = { 'rbee.machines.v1': JSON.stringify(machines) }
  stored['rbee.hiveTokens.v1'] = JSON.stringify({ 'http://gpu:7835': 'rbee_t' })
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => stored[key] ?? null,
    setItem: (key: string, value: string) => {
      stored[key] = value
    },
  })
  unpaired = () => new Response(null, { status: 204 })
  vi.stubGlobal(
    'fetch',
    answering(
      async (url: string, init: RequestInit = {}) => {
        const path = new URL(url).pathname
        requests.push({ name: `${init.method ?? 'GET'} ${path}`, body: init.body && JSON.parse(String(init.body)) })
        if (path === '/health') return new Response('ok')
        if (path === '/v1/capabilities') return Response.json(capabilities)
        if (path === '/v1/pair') return unpaired()
        if (path === '/v1/jobs') return Response.json({ job_id: 'job-1' })
        if (init.method === 'DELETE') return Response.json({ state: 'cancelling' }, { status: 202 })
        const events = [{ type: 'result', value: modelList }, { type: 'done' }]
        return new Response(events.map((event) => `data: ${JSON.stringify(event)}\n\n`).join(''))
      },
      () => protocol,
    ),
  )
})
afterEach(() => {
  cleanup()
  vi.unstubAllGlobals()
})

const row = async (name: string) => {
  const label = await screen.findByText(name)
  return within(label.parentElement?.parentElement as HTMLElement)
}

it('shows the size of a ready model and starts it', async () => {
  render(<MachinesDashboard />)
  const ready = await row('Qwen2.5-0.5B-Instruct-GGUF')
  expect(ready.getByText(/379 MB/)).toBeTruthy()
  fireEvent.click(ready.getByRole('button', { name: /^Start/ }))
  expect(await ready.findByText('Started')).toBeTruthy()
  expect(requests.map((r) => r.body)).toContainEqual({
    operation: 'worker_spawn',
    model: 'Qwen/Qwen2.5-0.5B-Instruct-GGUF:qwen2.5-0.5b-instruct-q4_k_m.gguf',
  })
})

it('shows the percentage of a downloading model, with Cancel instead of Start', async () => {
  render(<MachinesDashboard />)
  const downloading = await row('Llama-3.2-3B-Instruct-GGUF')
  expect(downloading.getByText('Downloading 43%')).toBeTruthy()
  expect(downloading.queryByRole('button', { name: /^Start/ })).toBeNull()
  fireEvent.click(downloading.getByRole('button', { name: /^Cancel/ }))
  await vi.waitFor(() =>
    expect(requests.map((r) => r.name)).toContain('DELETE /v1/jobs/job-8a1d3b4e-2f50-4c0b-8b57-0d6f5b2f9a10'),
  )
})

it('says which side to update when a machine speaks another protocol, and offers nothing there', async () => {
  protocol = PROTOCOL + 1
  render(<MachinesDashboard />)
  expect(await screen.findByText(/newer than this page/)).toBeTruthy()
  expect(screen.queryByText('Models on this machine')).toBeNull()
  expect(requests.map((r) => r.name)).not.toContain('POST /v1/jobs')
})

it('keeps a machine that could not end the pairing, and removes it at the next try', async () => {
  vi.stubGlobal('confirm', () => true)
  unpaired = () => Response.json({ error: 'internal', message: 'The hive could not save this.' }, { status: 500 })
  render(<MachinesDashboard />)
  const remove = () => fireEvent.click(screen.getByRole('button', { name: 'Remove' }))
  await row('Qwen2.5-0.5B-Instruct-GGUF')
  remove()
  expect((await screen.findByRole('alert')).textContent).toContain('The hive could not save this.')
  expect(screen.getByText('gpu')).toBeTruthy()
  expect(window.localStorage.getItem('rbee.hiveTokens.v1')).toContain('rbee_t')

  unpaired = () => new Response(null, { status: 204 })
  remove()
  expect(await screen.findByText('No machines yet')).toBeTruthy()
  expect(window.localStorage.getItem('rbee.hiveTokens.v1')).toBe('{}')
})

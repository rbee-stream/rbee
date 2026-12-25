// @vitest-environment jsdom
// @vitest-environment-options { "url": "https://rbee.stream/connect" }

import { answering } from '@rbee/client/fake-answer'
import capabilities from '@rbee/client/fixtures/capabilities.json'
import refusals from '@rbee/client/fixtures/refusals.json'
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import { ConnectFlow } from './ConnectFlow'

afterEach(() => {
  cleanup()
  delete (window as { statsfor?: unknown }).statsfor
  vi.restoreAllMocks()
  vi.unstubAllGlobals()
})

it('says that text with a space is not an address, and lets the user try again', async () => {
  render(<ConnectFlow />)
  fireEvent.click(screen.getByRole('button', { name: /another computer/ }))
  fireEvent.change(screen.getByPlaceholderText('192.168.1.40'), { target: { value: 'my gpu box' } })
  fireEvent.click(screen.getByRole('button', { name: 'Connect' }))
  expect((await screen.findByRole('alert')).textContent).toContain('isn’t an address')
  expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Connect' }).disabled).toBe(false)
})

/** Finds the hive on this computer, which answers a request for its devices with this. */
const find = (devices: () => Response, protocol?: () => number) => {
  const fetch = async (url: string) => (url.endsWith('/health') ? new Response('ok') : devices())
  vi.stubGlobal('fetch', answering(fetch, protocol))
  render(<ConnectFlow />)
  fireEvent.click(screen.getByRole('button', { name: /on this computer/ }))
}
const refuse = ({ status, body }: { status: number; body: object }) => Response.json(body, { status })

it('asks for the pairing code, but not in a browser that is already paired', async () => {
  find(() => refuse(refusals.pairing_required))
  expect(await screen.findByRole('button', { name: 'Pair and save' })).toBeTruthy()
  expect(screen.getByPlaceholderText('XXXX-XXXX')).toBeTruthy()
  cleanup()
  find(() => Response.json(capabilities))
  expect(await screen.findByRole('button', { name: 'Save machine' })).toBeTruthy()
  expect(screen.queryByPlaceholderText('XXXX-XXXX')).toBeNull()
})

const lost = () => {
  throw new TypeError('Failed to fetch')
}
const failures = () => {
  const { statsfor } = window as unknown as { statsfor?: { q: unknown[][] } }
  return (statsfor?.q ?? []).filter(([name]) => name === 'machine_pair_fail').map(([, options]) => options)
}

it.each([
  ['answers with an error', () => new Response('disk is full', { status: 500 }), /disk is full/, 'error'],
  ['is lost', lost, /The machine did not answer\./, 'unreachable'],
])('asks for no code when the machine %s, and lets the user try again', async (_, devices, message, group) => {
  let answer: () => Response = devices
  find(() => answer())
  expect((await screen.findByRole('alert')).textContent).toMatch(message)
  expect(screen.queryByPlaceholderText('XXXX-XXXX')).toBeNull()
  expect(failures()).toEqual([{ group }])
  answer = () => Response.json(capabilities)
  fireEvent.click(screen.getByRole('button', { name: /on this computer/ }))
  expect(await screen.findByRole('button', { name: 'Save machine' })).toBeTruthy()
  expect(screen.queryByRole('alert')).toBeNull()
})

it('says that the machine did not answer when it is lost during the pairing', async () => {
  let answer: () => Response = () => refuse(refusals.pairing_required)
  find(() => answer())
  fireEvent.change(await screen.findByPlaceholderText('XXXX-XXXX'), { target: { value: 'JX6H-3KY4' } })
  answer = lost
  fireEvent.click(screen.getByRole('button', { name: 'Pair and save' }))
  expect((await screen.findByRole('alert')).textContent).toBe('The machine did not answer.')
  expect(failures()).toEqual([{ group: 'unreachable' }])
})

it('tells how to let this website in when the machine refuses it', async () => {
  find(() => refuse(refusals.origin_not_allowed))
  expect((await screen.findByRole('alert')).textContent).toContain('RBEE_ALLOWED_ORIGINS')
})

it('says which side to update when the machine speaks another protocol, and asks for no code', async () => {
  find(
    () => Response.json({ gpus: [] }),
    () => 1,
  )
  expect((await screen.findByRole('alert')).textContent).toContain('too old for this page')
  expect(screen.queryByRole('button', { name: 'Pair and save' })).toBeNull()
  expect(screen.getByRole<HTMLButtonElement>('button', { name: /on this computer/ }).disabled).toBe(false)
})

it('says why a machine on the network was not found, by the browser', async () => {
  const targets: unknown[] = []
  vi.stubGlobal('fetch', async (_: string, init?: RequestInit) => {
    targets.push((init as { targetAddressSpace?: string } | undefined)?.targetAddressSpace)
    throw new TypeError('Failed to fetch')
  })
  const agent = vi.spyOn(navigator, 'userAgent', 'get')
  const look = async (userAgent: string) => {
    agent.mockReturnValue(userAgent)
    render(<ConnectFlow />)
    fireEvent.click(screen.getByRole('button', { name: /another computer/ }))
    fireEvent.change(screen.getByPlaceholderText('192.168.1.40'), { target: { value: 'gpu-box' } })
    fireEvent.click(screen.getByRole('button', { name: 'Connect' }))
    const text = (await screen.findByRole('alert')).textContent
    cleanup()
    return text
  }
  const chrome = await look('Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 Chrome/142.0.0.0 Safari/537.36')
  expect(chrome).toContain('firewall must allow port 7835')
  // Chrome would refuse the name of another machine without this.
  expect(targets).toEqual(['local'])
  const firefox = await look('Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0')
  expect(firefox).toContain('Use Chrome or Edge')
  expect(firefox).not.toContain('firewall')
  expect(firefox).toContain('http://gpu-box:7835')
})

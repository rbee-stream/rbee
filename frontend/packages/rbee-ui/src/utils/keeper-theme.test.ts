import { beforeAll, beforeEach, expect, it, vi } from 'vitest'
import { followKeeperTheme } from './keeper-theme'

const keeper = new MessageChannel().port1
const post = (source: MessageEventSource, data: unknown) =>
  window.dispatchEvent(new MessageEvent('message', { source, data }))
const theme = () => document.documentElement.className

beforeAll(() => {
  vi.stubGlobal('localStorage', { setItem: vi.fn() })
  followKeeperTheme()
})
beforeEach(() => {
  vi.stubGlobal('parent', keeper)
  document.documentElement.className = 'light'
})

it('follows the page that has it in a frame', () => {
  post(keeper, { type: 'theme', theme: 'dark' })
  expect(theme()).toBe('dark')
  expect(localStorage.setItem).toHaveBeenLastCalledWith('theme', 'dark')
})

it.each([
  ['another page', new MessageChannel().port1, { type: 'theme', theme: 'dark' }],
  ['another message', keeper, { type: 'other', theme: 'dark' }],
  ['an unknown theme', keeper, { type: 'theme', theme: 'x y' }],
  ['no data', keeper, null],
])('ignores %s', (_, source, data) => {
  post(source, data)
  expect(theme()).toBe('light')
})

it('takes no theme when it is in no frame', () => {
  vi.stubGlobal('parent', window)
  post(window, { type: 'theme', theme: 'dark' })
  expect(theme()).toBe('light')
})

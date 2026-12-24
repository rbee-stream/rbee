import { beforeAll, beforeEach, expect, it, vi } from 'vitest'
import { followKeeperTheme } from './keeper-theme'

const post = (origin: string, data: unknown) => window.dispatchEvent(new MessageEvent('message', { origin, data }))
const theme = () => document.documentElement.className

beforeAll(() => {
  vi.stubGlobal('localStorage', { setItem: vi.fn() })
  followKeeperTheme()
})
beforeEach(() => {
  document.documentElement.className = 'light'
})

it.each(['http://localhost:7843', 'tauri://localhost', 'http://tauri.localhost', 'https://tauri.localhost'])(
  'follows the keeper at %s',
  (origin) => {
    post(origin, { type: 'theme', theme: 'dark' })
    expect(theme()).toBe('dark')
    expect(localStorage.setItem).toHaveBeenLastCalledWith('theme', 'dark')
  },
)

it.each([
  ['another page', 'http://localhost:9999', { type: 'theme', theme: 'dark' }],
  ['another message', 'tauri://localhost', { type: 'other', theme: 'dark' }],
  ['an unknown theme', 'tauri://localhost', { type: 'theme', theme: 'x y' }],
  ['no data', 'tauri://localhost', null],
])('ignores %s', (_, origin, data) => {
  post(origin, data)
  expect(theme()).toBe('light')
})

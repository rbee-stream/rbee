import { fireEvent, render, screen } from '@testing-library/react'
import { createElement } from 'react'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { ThemeToggle } from '../molecules/ThemeToggle/ThemeToggle'
import { chooseTheme, onThemeChange, shownTheme, startTheme } from './theme'

let system: { matches: boolean; change: () => void }

beforeEach(() => {
  system = { matches: false, change: () => {} }
  const stored = new Map<string, string>()
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => stored.get(key) ?? null,
    setItem: (key: string, value: string) => stored.set(key, value),
  })
  vi.stubGlobal('matchMedia', () => ({
    get matches() {
      return system.matches
    },
    addEventListener: (_: string, listener: () => void) => {
      system.change = listener
    },
  }))
})
afterEach(() => {
  document.documentElement.className = ''
  vi.unstubAllGlobals()
})

function systemTurns(dark: boolean) {
  system.matches = dark
  system.change()
}

it('follows the system until a theme is chosen, and then no more', () => {
  document.documentElement.className = 'other'
  startTheme()
  expect(shownTheme()).toBe('light')
  systemTurns(true)
  expect(shownTheme()).toBe('dark')

  render(createElement(ThemeToggle))
  fireEvent.click(screen.getByRole('button'))
  expect(shownTheme()).toBe('light')
  systemTurns(false)
  systemTurns(true)
  expect(document.documentElement.className).toBe('other light')
})

it('starts with the theme that was chosen, and not with another value', () => {
  chooseTheme('dark')
  document.documentElement.className = ''
  startTheme()
  expect(shownTheme()).toBe('dark')
  localStorage.setItem('theme', 'system')
  startTheme()
  expect(shownTheme()).toBe('light')
})

it('leaves the change to the owner of the theme when the app has one', () => {
  const setTheme = vi.fn()
  render(createElement(ThemeToggle, { setTheme }))
  fireEvent.click(screen.getByRole('button'))
  expect(setTheme).toHaveBeenCalledWith('dark')
  expect([shownTheme(), localStorage.getItem('theme')]).toEqual(['light', null])
})

it('tells of a change until it is stopped', async () => {
  const changed = vi.fn()
  const stop = onThemeChange(changed)
  chooseTheme('dark')
  await vi.waitFor(() => expect(changed).toHaveBeenCalledTimes(1))
  stop()
  chooseTheme('light')
  await Promise.resolve()
  expect(changed).toHaveBeenCalledTimes(1)
})

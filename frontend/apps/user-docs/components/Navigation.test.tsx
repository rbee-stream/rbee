// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, expect, it, vi } from 'vitest'
import pages from '@/app/_meta'
import { Navigation } from './Navigation'

vi.mock('next/navigation', () => ({ usePathname: () => '/first-model' }))
afterEach(cleanup)

it('lists every page of the docs in the menu of a phone, and closes when one is chosen', () => {
  render(<Navigation />)
  fireEvent.click(screen.getByRole('button', { name: 'Open navigation menu' }))
  const menu = within(screen.getByRole('dialog'))
  const links = menu.getAllByRole('link').map((link) => [link.textContent, link.getAttribute('href')])
  for (const [name, title] of Object.entries(pages)) {
    expect(links).toContainEqual([title, name === 'index' ? '/' : `/${name}`])
  }
  const here = menu.getByRole('link', { name: 'First model' })
  expect(here.getAttribute('aria-current')).toBe('page')
  // jsdom can not go to another page.
  here.addEventListener('click', (event) => event.preventDefault())
  fireEvent.click(here)
  expect(screen.queryByRole('dialog')).toBeNull()
})

// @vitest-environment jsdom

import { cleanup, fireEvent, render, screen, within } from '@testing-library/react'
import { afterEach, beforeAll, expect, it, vi } from 'vitest'
import { FilterDropdown } from './FilterDropdown'
import { FilterMultiSelect } from './FilterMultiSelect'

const OPTIONS = [
  { value: 'en', label: 'English' },
  { value: 'fr', label: 'French' },
]

beforeAll(() => {
  // What the lists need and jsdom lacks
  window.HTMLElement.prototype.scrollIntoView = () => {}
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe() {}
      unobserve() {}
      disconnect() {}
    },
  )
})
afterEach(cleanup)

it('has nothing to press in the field of languages that a mouse can not press', async () => {
  const change = vi.fn()
  render(
    <FilterMultiSelect label="Languages" values={['en', 'fr']} onChange={change} options={OPTIONS} placeholder="Any" />,
  )
  const field = screen.getByRole('button')
  expect(field.querySelectorAll('svg')).toHaveLength(1)
  fireEvent.click(field)
  fireEvent.click(await screen.findByLabelText('English'))
  expect(change).toHaveBeenCalledWith(['fr'])
})

it('lets a chosen filter be taken away', async () => {
  const change = vi.fn()
  render(<FilterDropdown label="Type" value="en" onChange={change} options={OPTIONS} />)
  fireEvent.keyDown(screen.getByRole('combobox'), { key: 'Enter' })
  fireEvent.click(within(await screen.findByRole('listbox')).getByText('Any'))
  expect(change).toHaveBeenCalledWith(undefined)
})

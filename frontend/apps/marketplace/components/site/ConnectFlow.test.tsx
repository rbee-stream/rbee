// @vitest-environment jsdom
import { cleanup, fireEvent, render, screen } from '@testing-library/react'
import { afterEach, expect, it } from 'vitest'
import { ConnectFlow } from './ConnectFlow'

afterEach(cleanup)

it('says that text with a space is not an address, and lets the user try again', async () => {
  render(<ConnectFlow />)
  fireEvent.click(screen.getByRole('button', { name: /another computer/ }))
  fireEvent.change(screen.getByPlaceholderText('192.168.1.40'), { target: { value: 'my gpu box' } })
  fireEvent.click(screen.getByRole('button', { name: 'Connect' }))
  expect((await screen.findByRole('alert')).textContent).toContain('isn’t an address')
  expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Connect' }).disabled).toBe(false)
})

import { render } from '@testing-library/react'
import { expect, it } from 'vitest'
import { Button } from '../atoms/Button/Button'
import { Input } from '../atoms/Input/Input'
import { Select, SelectTrigger } from '../atoms/Select/Select'
import { disabledLook } from './disabled'

it('gives each control the same look when it is disabled, light in the light theme', () => {
  const { container } = render(
    <>
      <Button disabled />
      <Input disabled />
      <Select disabled>
        <SelectTrigger />
      </Select>
    </>,
  )
  const controls = [...container.querySelectorAll('button, input')]
  expect(controls).toHaveLength(3)
  for (const { classList } of controls) {
    expect([...classList]).toEqual(expect.arrayContaining(disabledLook.split(' ')))
    expect([...classList].filter((name) => /^disabled:.*#/.test(name))).toEqual([])
  }
})

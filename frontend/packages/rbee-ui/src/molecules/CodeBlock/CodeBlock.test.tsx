import { readFileSync } from 'node:fs'
import path from 'node:path'
import { render } from '@testing-library/react'
import { expect, it } from 'vitest'
import { CodeBlock } from './CodeBlock'

it('colours code, in colours that the theme has', () => {
  const { container } = render(
    <>
      <CodeBlock language="ts" code={'// why\nconst half = call("text", 0.5)'} />
      <CodeBlock language="diff" code="plain" />
      <CodeBlock language="html" code={'<a href="x">y</a>'} />
    </>,
  )
  const used = new Set([...container.innerHTML.matchAll(/var\((--[\w-]+)\)/g)].map((match) => match[1]))
  expect(used).toContain('--syntax-comment')
  expect(used).toContain('--syntax-keyword')
  expect(used).toContain('--syntax-string')
  expect(used).toContain('--syntax-number')
  expect(used).toContain('--syntax-function')
  const tokens = readFileSync(path.join(import.meta.dirname, '../../tokens/theme-tokens.css'), 'utf8')
  expect([...used].filter((name) => !tokens.includes(`${name}:`))).toEqual([])
})

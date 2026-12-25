import { expect, it } from 'vitest'
import { wantsMarkdown } from './markdown'

it.each([
  ['text/markdown', true],
  ['text/html, Text/Markdown', true],
  ['text/markdown;q=0.8, text/html;q=0.8', true],
  ['text/markdown;q=0.5, text/html', false],
  ['text/markdown;q=0', false],
  ['text/html,application/xhtml+xml,*/*;q=0.8', false],
  ['*/*', false],
  ['', false],
])('Accept: %s', (accept, wanted) => {
  expect(wantsMarkdown(new Request('https://rbee.stream/', { headers: { accept } }))).toBe(wanted)
})

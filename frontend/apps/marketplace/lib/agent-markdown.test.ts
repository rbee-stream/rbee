import { expect, it } from 'vitest'
import { htmlToMarkdown } from './agent-markdown'

const page = new URL('https://rbee.stream/models')
const linkTo = (href: string) =>
  htmlToMarkdown(`<main><a href="${href}">x</a></main>`, page).markdown.match(/\[x\]\((.*)\)/)?.[1]

it('links to the Markdown of pages, and to other things as they are', () => {
  expect(linkTo('/')).toBe('https://rbee.stream/index.md')
  expect(linkTo('/machines')).toBe('https://rbee.stream/machines.md')
  expect(linkTo('/models/huggingface/org--model-v0.3')).toBe(
    'https://rbee.stream/models/huggingface/org--model-v0.3.md',
  )
  expect(linkTo('https://docs.rbee.stream/settings')).toBe('https://docs.rbee.stream/settings.md')
  for (const other of ['https://rbee.stream/install', 'https://rbee.stream/install.sh', 'https://github.com/a/b']) {
    expect(linkTo(other)).toBe(other)
  }
})

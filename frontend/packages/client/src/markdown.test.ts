import { expect, it } from 'vitest'
import {
  canonicalLink,
  markdownPath,
  markdownRequest,
  markdownResponse,
  wantsMarkdown,
  withMarkdownLink,
} from './markdown'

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

const asks = (path: string, accept = 'text/html') =>
  markdownRequest(new Request(`https://rbee.stream${path}`, { headers: { accept } }))

it.each([
  ['/', '/index.md'],
  ['/models', '/models.md'],
  ['/models/huggingface/a%2Fb-v0.3', '/models/huggingface/a%2Fb-v0.3.md'],
])('the Markdown of %s is at %s, and as text beside it', (page, path) => {
  expect(markdownPath(page)).toBe(path)
  expect(asks(path)).toEqual({ page, type: 'text/markdown', named: true })
  expect(asks(path.replace(/md$/, 'txt'))).toEqual({ page, type: 'text/plain', named: true })
})

it('a slash at the end makes no other page', () => {
  expect(markdownPath('/models/')).toBe('/models.md')
  expect(asks('/models/', 'text/markdown')).toEqual({ page: '/models', type: 'text/markdown', named: false })
})

it('only a request that reads can want Markdown', () => {
  expect(asks('/models')).toBeNull()
  expect(markdownRequest(new Request('https://rbee.stream/models.md', { method: 'POST' }))).toBeNull()
})

it('the answer says what it is, and keeps how long it may be kept', async () => {
  const from = new Response('', { headers: { 'cache-control': 'max-age=5', etag: '"1"', 'x-other': '1' } })
  const answer = markdownResponse('# Models', 'text/plain', canonicalLink('https://rbee.stream/models'), from)
  expect(Object.fromEntries(answer.headers)).toEqual({
    'cache-control': 'max-age=5',
    'content-type': 'text/plain; charset=utf-8',
    etag: '"1"',
    link: '<https://rbee.stream/models>; rel="canonical"',
    vary: 'Accept',
    'x-markdown-tokens': '2',
    'x-robots-tag': 'noindex',
  })
  const html = withMarkdownLink(new Response('<p>', { headers: { vary: 'rsc' } }), new URL('https://rbee.stream/'))
  expect(html.headers.get('vary')).toBe('rsc, Accept')
  expect(html.headers.get('link')).toBe('<https://rbee.stream/index.md>; rel="alternate"; type="text/markdown"')
})

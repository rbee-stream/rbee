// Runs in plain Node, as the scripts do.
import assert from 'node:assert/strict'
import { test } from 'node:test'
import worker from './worker.ts'

const FILES = {
  '/first-model.md': ['text/markdown', '# First model\n'],
  '/first-model': ['text/html', '<html></html>'],
}
/** As the static files of Cloudflare: a HEAD request gets no body. */
const ASSETS = {
  async fetch(request) {
    const [type, text] = FILES[new URL(request.url).pathname] ?? []
    if (!type) return new Response('Not found', { status: 404 })
    if (request.headers.get('if-none-match') === '"1"') return new Response(null, { status: 304 })
    return new Response(request.method === 'HEAD' ? null : text, { headers: { 'content-type': type, etag: '"1"' } })
  },
}
const ask = (path, init) => worker.fetch(new Request(`https://docs.rbee.stream${path}`, init), { ASSETS })

test('gives a page as Markdown, and HEAD the same headers', async () => {
  const get = await ask('/first-model.md')
  assert.equal(await get.text(), '# First model\n')
  assert.equal(get.headers.get('x-markdown-tokens'), '4')
  const head = await ask('/first-model.md', { method: 'HEAD' })
  assert.deepEqual([...head.headers], [...get.headers])
})

test('keeps the condition of a request', async () => {
  assert.equal((await ask('/first-model.md', { headers: { 'if-none-match': '"1"' } })).status, 304)
})

test('gives the HTML with a link to its Markdown, and 404 for a page that is not there', async () => {
  const html = await ask('/first-model')
  assert.match(html.headers.get('link'), /first-model\.md>; rel="alternate"/)
  assert.equal((await ask('/nothing.md')).status, 404)
})

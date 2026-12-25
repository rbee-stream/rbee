import { expect, it } from 'vitest'
import worker from './worker'

const FILES: Record<string, [type: string, text: string]> = {
  '/first-model.md': ['text/markdown', '# First model\n'],
  '/first-model': ['text/html', '<html></html>'],
}
/** As the static files of Cloudflare: a HEAD request gets no body. */
const ASSETS = {
  async fetch(request: Request) {
    const file = FILES[new URL(request.url).pathname]
    if (!file) return new Response('Not found', { status: 404 })
    if (request.headers.get('if-none-match') === '"1"') return new Response(null, { status: 304 })
    const headers = { 'content-type': file[0], etag: '"1"' }
    return new Response(request.method === 'HEAD' ? null : file[1], { headers })
  },
}
const ask = (path: string, init?: RequestInit, origin = 'https://docs.rbee.stream') =>
  worker.fetch(new Request(origin + path, init), { ASSETS })

it('gives a page as Markdown, and HEAD the same headers', async () => {
  const get = await ask('/first-model.md')
  expect(await get.text()).toBe('# First model\n')
  expect(get.headers.get('x-markdown-tokens')).toBe('4')
  const head = await ask('/first-model.md', { method: 'HEAD' })
  expect([...head.headers]).toEqual([...get.headers])
})

it('keeps the condition of a request', async () => {
  expect((await ask('/first-model.md', { headers: { 'if-none-match': '"1"' } })).status).toBe(304)
})

it('gives the HTML with a link to its Markdown, and 404 for a page that is not there', async () => {
  const html = await ask('/first-model')
  expect(html.headers.get('link')).toMatch(/first-model\.md>; rel="alternate"/)
  expect((await ask('/nothing.md')).status).toBe(404)
})

it('sends plain HTTP on to HTTPS, and names no page by another address than its own', async () => {
  const http = 'http://docs.rbee.stream'
  for (const headers of [{ 'x-forwarded-proto': 'http' }, { 'cf-visitor': '{"scheme":"http"}' }]) {
    const answer = await ask('/first-model?a=1', { headers }, http)
    expect([answer.status, answer.headers.get('location')]).toEqual([301, 'https://docs.rbee.stream/first-model?a=1'])
  }
  // `wrangler dev` and the address of a preview
  for (const origin of [http, 'https://rbee-docs.example.workers.dev']) {
    const link = async (path: string) => (await ask(path, {}, origin)).headers.get('link')
    expect(await link('/first-model.md')).toBe('<https://docs.rbee.stream/first-model>; rel="canonical"')
    expect(await link('/first-model')).toContain('<https://docs.rbee.stream/first-model.md>; rel="alternate"')
  }
})

import { expect, it } from 'vitest'
import { version } from '../package.json'
import app from '../src/index'

it('sends the root to the workers page', async () => {
  const res = await app.request('/')
  expect(res.status).toBe(301)
  expect(res.headers.get('Location')).toBe('https://rbee.stream/workers')
})

it('reports its own version', async () => {
  const res = await app.request('/health')
  expect(await res.json()).toEqual({ status: 'ok', service: 'worker-catalog', version })
})

it.each([
  ['/workers/no-such-worker', 404],
  ['/workers/Not_An_Id', 400],
  ['/workers/llm-worker-rbee/PKGBUILD', 404],
])('answers %s with %i', async (path, status) => {
  expect((await app.request(path)).status).toBe(status)
})

it('refuses other methods', async () => {
  expect((await app.request('/workers', { method: 'POST' })).status).toBe(405)
})

it('answers browsers of the site, and no other origin', async () => {
  const allowed = async (Origin: string) =>
    (await app.request('/workers', { headers: { Origin } })).headers.get('Access-Control-Allow-Origin')
  expect(await allowed('https://rbee.stream')).toBe('https://rbee.stream')
  expect(await allowed('https://example.com')).toBeNull()
})

it('sets security headers', async () => {
  const res = await app.request('/workers')
  expect(res.headers.get('X-Content-Type-Options')).toBe('nosniff')
  expect(res.headers.get('Content-Security-Policy')).toContain("default-src 'none'")
})

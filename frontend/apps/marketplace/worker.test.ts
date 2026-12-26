import { renderToStaticMarkup } from 'react-dom/server'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import { GET } from './app/agent-md/[...path]/route'
import HuggingFaceModelDetailPage from './app/models/huggingface/[slug]/page'
import ModelsPage from './app/models/page'
import { GET as sitemap } from './app/sitemap.xml/route'
import recorded from './lib/fixtures/huggingface.json'
import worker from './worker'

const app = vi.hoisted(() => ({ fetch: async (_: Request): Promise<Response> => new Response() }))
vi.mock('./.open-next/worker.js', () => ({ default: { fetch: (request: Request) => app.fetch(request) } }))

let stored: Map<string, Response>
/** What HuggingFace answers for a part of an address; 404 for the rest */
let upstream: Record<string, () => Response>

beforeEach(() => {
  stored = new Map()
  upstream = {
    '/tree/main': () => Response.json([{ path: 'model-Q4_K_M.gguf', size: 4e9 }]),
    '/api/models/': () => Response.json(recorded.gated.model),
    '/api/models?': () => Response.json([]),
  }
  vi.spyOn(console, 'error').mockImplementation(() => {})
  vi.stubGlobal('caches', {
    default: {
      match: async (key: Request) => stored.get(key.url)?.clone(),
      put: async (key: Request, page: Response) => void stored.set(key.url, page),
    },
  })
  vi.stubGlobal('fetch', async (url: string) => {
    const answer = Object.entries(upstream).find(([part]) => url.includes(part))?.[1]
    return answer?.() ?? new Response('', { status: 404 })
  })
})
afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

/** Asks the Worker, and waits until it has stored what it stores */
async function ask(path: string, headers: Record<string, string> = {}) {
  const waiting: Promise<unknown>[] = []
  const answer = await worker.fetch(
    new Request(`https://rbee.stream${path}`, { headers }),
    {},
    { waitUntil: (work: Promise<unknown>) => waiting.push(work) },
  )
  await Promise.all(waiting)
  return answer
}
const origin = (answer: Response) => answer.headers.get('x-page-cache') ?? 'rendered'

/** Asks the Worker for a page, and says where the answer came from */
async function visit(page: () => Promise<React.ReactNode>) {
  app.fetch = async () =>
    new Response(renderToStaticMarkup(await page()), { headers: { 'content-type': 'text/html; charset=utf-8' } })
  const answer = await ask('/models')
  expect(answer.status).toBe(200)
  return origin(answer)
}

/** The app with the route of the hand-written Markdown, and one page without that */
async function appFetch(request: Request): Promise<Response> {
  const { pathname } = new URL(request.url)
  // As Next does
  if (pathname !== '/' && pathname.endsWith('/'))
    return Response.redirect(new URL(pathname.slice(0, -1), request.url), 308)
  if (pathname.startsWith('/agent-md/')) return GET(request)
  if (pathname !== '/') return new Response('', { status: 404, headers: { 'content-type': 'text/html' } })
  const html = '<html><head><title>Home</title></head><body><main><h1>Home</h1></main></body></html>'
  return new Response(html, { headers: { 'content-type': 'text/html', 'cache-control': 's-maxage=60', vary: 'rsc' } })
}

const refused = () => new Response('', { status: 429 })
const modelPage = () => HuggingFaceModelDetailPage({ params: Promise.resolve({ slug: 'a%2Fb' }) })
const modelsPage = () => ModelsPage()

it.each([
  ['the files of a model', modelPage, '/tree/main'],
  ['the model card', modelPage, '/raw/main/README.md'],
  ['the popular models', modelsPage, '/api/models?'],
  ['the sizes in the list', modelsPage, '/tree/main'],
])('does not keep a page without %s', async (_, page, part) => {
  const working = upstream
  upstream = { [part]: refused, ...Object.fromEntries(Object.entries(working).filter(([key]) => key !== part)) }
  expect(await visit(page)).toBe('rendered')
  upstream = working
  expect(await visit(page)).toBe('rendered')
  expect(await visit(page)).toBe('HIT')
})

it('keeps Markdown at the edge, in each form for itself', async () => {
  app.fetch = appFetch
  for (const path of ['/models.md', '/models.txt', '/models/huggingface/a%2Fb.md', '/index.md', '/']) {
    const first = await ask(path)
    const second = await ask(path)
    expect([first.status, origin(first), origin(second)]).toEqual([200, 'rendered', 'HIT'])
    expect(await second.text()).toBe(await first.text())
    expect(second.headers.get('cache-control')).toBe(first.headers.get('cache-control') ?? 'no-cache')
    for (const name of ['content-type', 'link', 'vary']) {
      expect(second.headers.get(name)).toBe(first.headers.get(name))
    }
  }
  expect((await ask('/models.md')).headers.get('content-type')).toContain('text/markdown')
  expect((await ask('/models.txt')).headers.get('content-type')).toContain('text/plain')
  const negotiated = await ask('/models', { accept: 'text/markdown' })
  expect(origin(negotiated)).toBe('HIT')
  expect(negotiated.headers.get('link')).toContain('<https://rbee.stream/models>; rel="canonical"')
  expect((await ask('/')).headers.get('content-type')).toBe('text/html')
})

it.each([
  ['/models.md', '/api/models?'],
  ['/models.md', '/tree/main'],
  ['/models/huggingface/a%2Fb.md', '/tree/main'],
  ['/models/huggingface/a%2Fb.md', '/raw/main/README.md'],
])('does not keep %s when it lacks what %s gives', async (path, part) => {
  app.fetch = appFetch
  const working = upstream
  upstream = { [part]: refused, ...Object.fromEntries(Object.entries(working).filter(([key]) => key !== part)) }
  expect((await ask(path)).status).toBe(200)
  upstream = working
  expect(origin(await ask(path))).toBe('rendered')
  expect(origin(await ask(path))).toBe('HIT')
})

it('answers 404 for the Markdown of a page that does not exist, and leaves the installer to the app', async () => {
  app.fetch = appFetch
  expect((await ask('/nothing.md')).status).toBe(404)
  app.fetch = async (request) => new Response(new URL(request.url).pathname, { status: 307 })
  const installer = await ask('/install', { accept: 'text/markdown' })
  expect([installer.status, await installer.text()]).toEqual([307, '/install'])
})

it('gives no sitemap without the popular models, and tells search engines to come back', async () => {
  app.fetch = () => sitemap()
  const popular = recorded.gated.model
  upstream = { ...upstream, '/api/models?': () => Response.json([popular]) }
  const whole = await ask('/sitemap.xml')
  expect([whole.status, whole.headers.get('content-type')]).toEqual([200, 'application/xml'])
  const text = await whole.text()
  expect(text).toContain('<loc>https://rbee.stream/workers</loc>')
  expect(text).toContain(`<loc>https://rbee.stream/models/huggingface/${encodeURIComponent(popular.id)}</loc>`)
  upstream = { ...upstream, '/api/models?': refused }
  const answer = await ask('/sitemap.xml')
  expect([answer.status, answer.headers.get('retry-after')]).toEqual([503, '60'])
})

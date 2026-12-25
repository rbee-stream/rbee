import { renderToStaticMarkup } from 'react-dom/server'
import { afterEach, beforeEach, expect, it, vi } from 'vitest'
import HuggingFaceModelDetailPage from './app/models/huggingface/[slug]/page'
import ModelsPage from './app/models/page'
import recorded from './lib/fixtures/huggingface.json'
import worker from './worker'

const app = vi.hoisted(() => ({ fetch: async (): Promise<Response> => new Response() }))
vi.mock('./.open-next/worker.js', () => ({ default: { fetch: () => app.fetch() } }))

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

/** Asks the Worker for a page, and says where the answer came from */
async function visit(page: () => Promise<React.ReactNode>) {
  app.fetch = async () =>
    new Response(renderToStaticMarkup(await page()), { headers: { 'content-type': 'text/html; charset=utf-8' } })
  const waiting: Promise<unknown>[] = []
  const answer = await worker.fetch(
    new Request('https://rbee.stream/models'),
    {},
    {
      waitUntil: (work: Promise<unknown>) => waiting.push(work),
    },
  )
  await Promise.all(waiting)
  expect(answer.status).toBe(200)
  return answer.headers.get('x-page-cache') ?? 'rendered'
}

const refused = () => new Response('', { status: 429 })
const modelPage = () => HuggingFaceModelDetailPage({ params: Promise.resolve({ slug: 'a%2Fb' }) })
const modelsPage = () => ModelsPage({ searchParams: Promise.resolve({}) })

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

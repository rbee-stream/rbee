// docs.rbee.stream Worker: the static Nextra export, plus Markdown for AI agents.
//
// scripts/build-markdown.mjs writes a Markdown copy of every page next to its HTML (out/<page>.md).
// The same Markdown is served for `/<page>.md`, for `/<page>.txt` (as text/plain, so browsers show it
// inline), and for `/<page>` when the request sends `Accept: text/markdown`.
//
// Next's static export also writes `out/<page>.txt`: the page data its client-side navigation fetches
// (with an `RSC` header and `?_rsc=`). Those requests still get that file.

interface Env {
  ASSETS: { fetch: (request: Request | URL) => Promise<Response> }
}

/** The q-value the Accept header gives `type` (0 when it isn't listed). */
function quality(accept: string, type: string): number {
  for (const part of accept.split(',')) {
    const [name, ...params] = part.split(';').map((s) => s.trim().toLowerCase())
    if (name !== type) continue
    const q = params.find((p) => p.startsWith('q='))
    return q ? Number(q.slice(2)) || 0 : 1
  }
  return 0
}

/** True when the client asks for Markdown at least as much as for HTML. */
function wantsMarkdown(request: Request): boolean {
  const accept = request.headers.get('accept') ?? ''
  const md = quality(accept, 'text/markdown')
  return md > 0 && md >= quality(accept, 'text/html')
}

const markdownPath = (pathname: string) => `${pathname === '/' ? '/index' : pathname.replace(/\/$/, '')}.md`

const isNextNavigation = (request: Request, url: URL) => request.headers.has('rsc') || url.searchParams.has('_rsc')
const NOT_PAGE_TXT = new Set(['/llms.txt', '/llms-full.txt', '/robots.txt'])

function asMarkdown(res: Response, canonical: string, contentType = 'text/markdown; charset=utf-8'): Response {
  const out = new Response(res.body, res)
  out.headers.set('content-type', contentType)
  out.headers.set('vary', 'Accept')
  out.headers.set('link', `<${canonical}>; rel="canonical"`)
  out.headers.set('x-robots-tag', 'noindex')
  return out
}

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const url = new URL(request.url)
    const isPage = !/\.[a-z0-9]+$/i.test(url.pathname)

    if (url.pathname.endsWith('.md')) {
      const res = await env.ASSETS.fetch(request)
      const page = url.pathname === '/index.md' ? '/' : url.pathname.slice(0, -3)
      return res.ok ? asMarkdown(res, url.origin + page) : res
    }

    if (url.pathname.endsWith('.txt') && !NOT_PAGE_TXT.has(url.pathname) && !isNextNavigation(request, url)) {
      const page = url.pathname.slice(0, -4)
      const res = await env.ASSETS.fetch(new URL(`${page}.md`, url))
      if (res.ok) return asMarkdown(res, url.origin + (page === '/index' ? '/' : page), 'text/plain; charset=utf-8')
    }

    if (isPage && wantsMarkdown(request)) {
      const res = await env.ASSETS.fetch(new URL(markdownPath(url.pathname), url))
      if (res.ok) return asMarkdown(res, url.origin + url.pathname)
    }

    const res = await env.ASSETS.fetch(request)
    if (!isPage || !res.ok || !(res.headers.get('content-type') ?? '').includes('text/html')) return res
    const out = new Response(res.body, res)
    out.headers.append('vary', 'Accept')
    out.headers.append('link', `<${url.origin}${markdownPath(url.pathname)}>; rel="alternate"; type="text/markdown"`)
    return out
  },
}

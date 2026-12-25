// For the Workers of rbee.stream and docs.rbee.stream, which have a Markdown version of every page. It is served for
// `/<page>.md`, for `/<page>.txt` (as plain text, so browsers show it), and for `/<page>` when the request sends
// `Accept: text/markdown`. Both also send plain HTTP on to HTTPS.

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
export function wantsMarkdown(request: Request): boolean {
  const accept = request.headers.get('accept') ?? ''
  const md = quality(accept, 'text/markdown')
  return md > 0 && md >= quality(accept, 'text/html')
}

const withoutSlash = (path: string) => path.replace(/\/$/, '') || '/'

/** The path of the Markdown of a page: "/models" is at "/models.md", and "/" at "/index.md". */
export function markdownPath(page: string): string {
  const path = withoutSlash(page)
  return `${path === '/' ? '/index' : path}.md`
}

export interface MarkdownRequest {
  /** Path of the page, without a slash at its end */
  page: string
  type: 'text/markdown' | 'text/plain'
  /** Whether the address itself names the Markdown, with .md or .txt */
  named: boolean
}

/** Which page a request wants as Markdown, or null when it wants something else. */
export function markdownRequest(request: Request): MarkdownRequest | null {
  if (request.method !== 'GET' && request.method !== 'HEAD') return null
  const { pathname } = new URL(request.url)
  const [, page = '', ending] = /^(.+)\.(md|txt)$/.exec(pathname) ?? []
  if (ending) {
    return {
      page: page === '/index' ? '/' : page,
      type: ending === 'txt' ? 'text/plain' : 'text/markdown',
      named: true,
    }
  }
  return wantsMarkdown(request) ? { page: withoutSlash(pathname), type: 'text/markdown', named: false } : null
}

export const canonicalLink = (url: string) => `<${url}>; rel="canonical"`

/** The answer with the Markdown of a page. `link` is its canonicalLink; `from` is the answer the text was in. */
export function markdownResponse(markdown: string, type: MarkdownRequest['type'], link: string, from: Response) {
  const headers = new Headers({
    'content-type': `${type}; charset=utf-8`,
    vary: 'Accept',
    link,
    'x-robots-tag': 'noindex',
    // Rough count, so agents can budget context before reading.
    'x-markdown-tokens': String(Math.ceil(markdown.length / 4)),
  })
  for (const name of ['cache-control', 'etag']) {
    const value = from.headers.get(name)
    if (value) headers.set(name, value)
  }
  return new Response(markdown, { status: from.status, headers })
}

/**
 * The answer to a visitor who came over plain HTTP, or null for the others. Without it every page is there twice.
 * The scheme headers come from Cloudflare's edge; `wrangler dev` presents requests as http:// with the name of the site
 * too but doesn't send them, so local development isn't redirected.
 */
export function httpsRedirect(request: Request): Response | null {
  const url = new URL(request.url)
  const visitorScheme =
    request.headers.get('x-forwarded-proto') ?? request.headers.get('cf-visitor')?.match(/"scheme":"(\w+)"/)?.[1]
  if (url.protocol !== 'http:' || visitorScheme !== 'http') return null
  url.protocol = 'https:'
  return Response.redirect(url.href, 301)
}

/** An HTML page that tells caches that the answer depends on Accept, and agents where its Markdown is. */
export function withMarkdownLink(html: Response, url: URL): Response {
  const answer = new Response(html.body, html)
  answer.headers.append('vary', 'Accept')
  answer.headers.append('link', `<${url.origin}${markdownPath(url.pathname)}>; rel="alternate"; type="text/markdown"`)
  return answer
}

/** The block at the start of the Markdown of a page */
export function frontMatter({ title, description, url }: { title: string; description?: string; url: string }): string {
  return [
    '---',
    `title: ${JSON.stringify(title)}`,
    ...(description ? [`description: ${JSON.stringify(description)}`] : []),
    `url: ${url}`,
    '---',
  ].join('\n')
}

// For the Workers of rbee.stream and docs.rbee.stream, which have a Markdown version of every page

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

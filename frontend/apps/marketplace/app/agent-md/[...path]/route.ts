// Hand-written Markdown for agents (lib/markdown-pages.ts). worker.ts sends Markdown requests for
// /<page> here as /agent-md/<page>, and converts the page's HTML instead when this answers 404.
import { pageToMarkdown, renderMarkdownPage } from '@/lib/markdown-pages'
import { unavailable } from '@/lib/upstream'

export const revalidate = 3600

export async function GET(request: Request) {
  const url = new URL(request.url)
  url.pathname = url.pathname.replace(/^\/agent-md/, '') || '/'
  const page = await renderMarkdownPage(url).catch(unavailable)
  if (page instanceof Response) return page
  if (!page) return new Response('No hand-written Markdown for this page', { status: 404 })
  return new Response(pageToMarkdown(page), {
    headers: { 'content-type': 'text/markdown; charset=utf-8', 'x-robots-tag': 'noindex' },
  })
}

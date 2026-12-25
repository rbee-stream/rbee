// docs.rbee.stream Worker: the static Nextra export, plus Markdown for AI agents.
//
// scripts/build-markdown.mjs writes a Markdown copy of every page next to its HTML (out/<page>.md). Which requests get
// it is in @rbee/client/markdown.
//
// Next's static export also writes `out/<page>.txt`: the page data its client-side navigation fetches
// (with an `RSC` header and `?_rsc=`). Those requests still get that file.

import {
  canonicalLink,
  httpsRedirect,
  markdownPath,
  markdownRequest,
  markdownResponse,
  withMarkdownLink,
} from '@rbee/client/markdown'
import { DOCS_URL } from './lib/site'

interface Env {
  ASSETS: { fetch: (request: Request) => Promise<Response> }
}

const isNextNavigation = (request: Request, url: URL) => request.headers.has('rsc') || url.searchParams.has('_rsc')
const NOT_PAGES = new Set(['/llms.txt', '/llms-full.txt', '/robots.txt'])

export default {
  async fetch(request: Request, env: Env): Promise<Response> {
    const redirect = httpsRedirect(request)
    if (redirect) return redirect
    const url = new URL(request.url)
    const asked = NOT_PAGES.has(url.pathname) || isNextNavigation(request, url) ? null : markdownRequest(request)
    if (asked) {
      // With GET also for a HEAD request, because the headers count the text. The runtime sends no body then.
      const { headers } = request
      const file = await env.ASSETS.fetch(new Request(new URL(markdownPath(asked.page), url), { headers }))
      if (file.status === 304) return file
      if (file.ok) {
        return markdownResponse(await file.text(), asked.type, canonicalLink(DOCS_URL + asked.page), file)
      }
    }
    const res = await env.ASSETS.fetch(request)
    const isPage = res.ok && (res.headers.get('content-type') ?? '').includes('text/html')
    return isPage ? withMarkdownLink(res, new URL(DOCS_URL + url.pathname)) : res
  },
}

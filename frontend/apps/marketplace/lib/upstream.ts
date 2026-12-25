// Model pages show data of HuggingFace and CivitAI. Only a model that does not exist is a 404. A rate limit or an
// outage is a 503, because search engines drop pages that are 404 and come back to those that are 503.

/** In every page that lacks something because HuggingFace did not give it. Such a page is not kept at the edge. */
export const INCOMPLETE = 'UPSTREAM_INCOMPLETE'

/** The same for Markdown, as a header of its answer */
export const INCOMPLETE_HEADER = 'x-upstream-incomplete'

/** The digest that Next puts in the page of an UpstreamError, where the message is left out. */
export const UNAVAILABLE = 'UPSTREAM_UNAVAILABLE'

/** HuggingFace or CivitAI refused a request or could not be reached. */
export class UpstreamError extends Error {
  readonly digest = UNAVAILABLE

  constructor(
    source: string,
    /** Absent when there was no answer */
    readonly status?: number,
  ) {
    super(status ? `${source} answered ${status}` : `${source} could not be reached`)
    this.name = 'UpstreamError'
  }
}

/** Whether the thing that was asked for does not exist. HuggingFace answers 401 for an unknown or private repository. */
export function isMissing(error: unknown): boolean {
  return error instanceof UpstreamError && [400, 401, 404, 410].includes(error.status ?? 0)
}

/** For `catch`: null for a thing that does not exist. An outage stays an error. */
export function nullIfMissing(error: unknown): null {
  if (isMissing(error)) return null
  throw error
}

/** GET an address; an answer that is not ok is an UpstreamError. Kept for an hour where Next has a cache. */
export async function fetchUpstream(source: string, url: string, headers: HeadersInit = {}): Promise<Response> {
  const response = await fetch(url, { headers, next: { revalidate: 3600 } }).catch(() => undefined)
  if (!response?.ok) throw new UpstreamError(source, response?.status)
  return response
}

const RETRY = { 'retry-after': '60' }

/** The answer of a route for an error: 503 for an UpstreamError. Others are thrown again. */
export function unavailable(error: unknown): Response {
  if (!(error instanceof UpstreamError)) throw error
  return new Response(`${error.message}. Try again in a minute.\n`, {
    status: 503,
    headers: { 'content-type': 'text/plain; charset=utf-8', ...RETRY },
  })
}

/** Next can only answer 500 when a page throws. This makes it 503 when an UpstreamError was the cause. */
export async function withUnavailableStatus(response: Response): Promise<Response> {
  if (response.status !== 500) return response
  const body = await response.text()
  const headers = new Headers(response.headers)
  if (!body.includes(UNAVAILABLE)) return new Response(body, { status: 500, headers })
  for (const [name, value] of Object.entries(RETRY)) headers.set(name, value)
  return new Response(body, { status: 503, headers })
}

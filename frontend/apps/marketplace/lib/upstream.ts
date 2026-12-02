// Model and worker pages render data from HuggingFace, CivitAI and the worker catalog. Only a
// model or worker that doesn't exist is a 404; a rate limit (429) or outage must not be, or search
// engines drop real pages after crawling too fast. Those errors are rethrown, so Next answers 500,
// which crawlers retry later.

/** True when an upstream fetch failed because the thing asked for doesn't exist. */
export function isMissing(error: unknown): boolean {
  const message = error instanceof Error ? error.message : String(error)
  // HuggingFace answers 401 for a repo that doesn't exist (or is private) when asked anonymously.
  return /API error: (400|401|404|410)\b/.test(message) || message.startsWith('Invalid CivitAI model ID')
}

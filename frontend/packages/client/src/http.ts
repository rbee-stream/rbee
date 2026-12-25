// Requests to a hive, and the tokens that let this browser make them.
//
// A hive obeys a website only after pairing: the hive prints a one-time code, the user types it on
// the site, and POST /v1/pair returns a bearer token, kept per machine URL in localStorage. A queen gives no
// tokens: its page asks for the queen's own key. The desktop app gives a page its token in the address
// (`#token=...`), which is kept for the tab only.
// Protocol: frontend/apps/user-docs/app/hive-api/page.md.

const TOKENS_KEY = 'rbee.hiveTokens.v1'

type Where = 'localStorage' | 'sessionStorage'

function readTokens(where: Where): Record<string, string> {
  try {
    const parsed = JSON.parse(window[where].getItem(TOKENS_KEY) ?? '{}') as unknown
    return parsed && typeof parsed === 'object' ? (parsed as Record<string, string>) : {}
  } catch {
    return {}
  }
}

function writeTokens(where: Where, tokens: Record<string, string>) {
  try {
    window[where].setItem(TOKENS_KEY, JSON.stringify(tokens))
  } catch {
    // Storage blocked (private mode): the user pairs again next visit.
  }
}

/** Take the token of this page's own hive or queen out of its address. */
export function takeTokenFromAddress() {
  const { origin, pathname, search, hash } = window.location
  const token = new URLSearchParams(hash.slice(1)).get('token')
  if (!token) return
  writeTokens('sessionStorage', { ...readTokens('sessionStorage'), [origin]: token })
  window.history.replaceState(null, '', pathname + search)
}

export function setHiveToken(hiveUrl: string, token: string) {
  forgetHiveToken(hiveUrl)
  writeTokens('localStorage', { ...readTokens('localStorage'), [hiveUrl]: token })
}

export function forgetHiveToken(hiveUrl: string) {
  for (const where of ['localStorage', 'sessionStorage'] as const) {
    const tokens = readTokens(where)
    if (!(hiveUrl in tokens)) continue
    delete tokens[hiveUrl]
    writeTokens(where, tokens)
  }
}

export function authHeaders(hiveUrl: string): Record<string, string> {
  const token = readTokens('sessionStorage')[hiveUrl] ?? readTokens('localStorage')[hiveUrl]
  return token ? { Authorization: `Bearer ${token}` } : {}
}

/** Why the hive refused a request from this browser. */
export type HivePairingReason = 'pairing_required' | 'invalid_token' | 'origin_not_allowed'

/**
 * The hive needs this browser to pair first (`pairing_required`, `invalid_token`), or refuses
 * this website altogether (`origin_not_allowed`). Show the pairing-code prompt for the first two.
 */
export class HivePairingError extends Error {
  readonly reason: HivePairingReason

  constructor(reason: HivePairingReason, message: string) {
    super(message)
    this.name = 'HivePairingError'
    this.reason = reason
  }
}

/** True for errors that pairing (again) fixes. */
export function needsPairing(error: unknown): error is HivePairingError {
  return error instanceof HivePairingError && error.reason !== 'origin_not_allowed'
}

/** Throws what a refused request means; `what` starts the message when the hive gave no known reason. */
export async function throwIfRefused(hiveUrl: string, res: Response, what: string): Promise<void> {
  if (res.ok) return
  const text = await res.text()
  let body: { error?: string; message?: string } = {}
  try {
    body = JSON.parse(text) as typeof body
  } catch {
    // Plain text: from a proxy.
  }
  if (res.status === 403 && body.error === 'origin_not_allowed') {
    throw new HivePairingError('origin_not_allowed', 'This machine does not accept requests from this website.')
  }
  if (res.status === 401 && body.error === 'invalid_token') {
    forgetHiveToken(hiveUrl)
    throw new HivePairingError(
      'invalid_token',
      'This machine no longer recognises this browser. Enter its pairing code again.',
    )
  }
  // The page of the daemon itself gets token_required, also for a stored token that is no longer valid.
  if (res.status === 401) {
    throw new HivePairingError(
      'pairing_required',
      'Pair this browser with the machine first: enter the pairing code it printed.',
    )
  }
  throw new Error(`${what} (${res.status}): ${body.message ?? text}`)
}

/** A fetch that gives up when the answer does not start within `timeoutMs`. */
export async function fetchWithTimeout(
  url: string,
  init: RequestInit,
  timeoutMs: number,
  controller = new AbortController(),
): Promise<Response> {
  const timer = setTimeout(() => controller.abort(), timeoutMs)
  try {
    return await fetch(url, { ...init, signal: controller.signal })
  } finally {
    clearTimeout(timer)
  }
}

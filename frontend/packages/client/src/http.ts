// Requests to a hive, and the tokens that let this browser make them.
//
// A hive obeys a website only after pairing: the hive prints a one-time code, the user types it on
// the site, and POST /v1/pair returns a bearer token, kept per machine URL in localStorage. A queen gives no
// tokens: its page asks for the queen's own key. The desktop app gives a page its token in the address
// (`#token=...`), which is kept for the tab only.
// Protocol: frontend/apps/user-docs/app/hive-api/page.md.
import type { AccessCode, Refusal } from './generated'
import { PROTOCOL, PROTOCOL_HEADER, VERSION_HEADER } from './generated'
import { isBroken, LostConnectionError } from './sse'

const TOKENS_KEY = 'rbee.hiveTokens.v1'

type Where = 'localStorage' | 'sessionStorage'

/** The tokens that could not be stored (private mode, no room). They last until this page is left. */
const unsaved: Partial<Record<Where, Record<string, string>>> = {}

function readTokens(where: Where): Record<string, string> {
  if (unsaved[where]) return unsaved[where]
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
    delete unsaved[where]
  } catch {
    unsaved[where] = tokens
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

/** Forget a token that the hive does not know any more, unless a pairing has put another in its place since then. */
export function forgetRefusedToken(hiveUrl: string, authorization: string | undefined) {
  if (authHeaders(hiveUrl).Authorization === authorization) forgetHiveToken(hiveUrl)
}

export function authHeaders(hiveUrl: string): Record<string, string> {
  const token = readTokens('sessionStorage')[hiveUrl] ?? readTokens('localStorage')[hiveUrl]
  return token ? { Authorization: `Bearer ${token}` } : {}
}

/** Why the hive refused a request from this browser. */
export type HivePairingReason = Extract<AccessCode, 'pairing_required' | 'invalid_token' | 'origin_not_allowed'>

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

function refusalIn(text: string): Partial<Refusal> {
  try {
    return JSON.parse(text) as Partial<Refusal>
  } catch {
    // Plain text: not from the routes of rbee.
    return {}
  }
}

/** Throws what a refused request means; `what` starts the message when the hive gave no known reason. */
export async function throwIfRefused(res: Response, what: string): Promise<void> {
  if (res.ok) return
  const text = await res.text()
  const body = refusalIn(text)
  if (body.error === 'origin_not_allowed') {
    throw new HivePairingError('origin_not_allowed', 'This machine does not accept requests from this website.')
  }
  if (body.error === 'invalid_token') {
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

/** The hive or queen and this page speak another protocol. The message says which of them to update. */
export class OtherVersionError extends Error {
  constructor(protocol: number, version: string) {
    const advice =
      protocol < PROTOCOL
        ? 'That is too old for this page. Install the newest version there and start it again.'
        : 'That is newer than this page. Load the page again.'
    super(`This machine has rbee ${version}. ${advice}`)
    this.name = 'OtherVersionError'
  }
}

function checkProtocol(res: Response) {
  const protocol = res.headers.get(PROTOCOL_HEADER)
  if (protocol === null) throw new Error(`Something else than rbee answers at this address (${res.status}).`)
  if (Number(protocol) !== PROTOCOL) {
    throw new OtherVersionError(Number(protocol), res.headers.get(VERSION_HEADER) ?? 'of another version')
  }
}

/** Whether an address means the computer of the browser itself */
export function isLoopback(url: string): boolean {
  const { hostname } = new URL(url)
  return hostname === '[::1]' || /^127(\.\d+){3}$/.test(hostname) || /(^|\.)localhost$/.test(hostname)
}

/**
 * Lets a page with HTTPS call http:// on another machine of the local network, in browsers that know this option (Chrome
 * and Edge). They ask the user first. For a name such as gpu-box they would else refuse it as mixed content.
 */
export function localNetwork(baseUrl: string): RequestInit {
  const needed =
    globalThis.window?.location?.protocol === 'https:' && baseUrl.startsWith('http:') && !isLoopback(baseUrl)
  // Not in the types of TypeScript yet
  return needed ? ({ targetAddressSpace: 'local' } as RequestInit) : {}
}

/**
 * Send a request to a hive or queen, with the token and the protocol of this page. Throws a `LostConnectionError` when
 * no answer starts within `timeoutMs`; the machine can still have got the request. Throws too when the answer comes
 * from a program that speaks another protocol. It can be a refusal: see `throwIfRefused`. A token that the hive does
 * not know any more is forgotten.
 */
export async function send(
  baseUrl: string,
  path: string,
  init: Omit<RequestInit, 'headers'> & { headers?: Record<string, string> },
  timeoutMs: number,
  controller = new AbortController(),
): Promise<Response> {
  const headers: Record<string, string> = {
    [PROTOCOL_HEADER]: String(PROTOCOL),
    ...authHeaders(baseUrl),
    ...init.headers,
  }
  // Outside the try: a text that can not be a header is a TypeError too, but no lost connection
  const sent = new Headers(headers)
  const timer = setTimeout(() => controller.abort(), timeoutMs)
  try {
    const res = await fetch(`${baseUrl}${path}`, {
      ...localNetwork(baseUrl),
      ...init,
      headers: sent,
      signal: controller.signal,
    })
    checkProtocol(res)
    if (res.status === 401 && refusalIn(await res.clone().text()).error === 'invalid_token') {
      forgetRefusedToken(baseUrl, headers.Authorization)
    }
    return res
  } catch (error) {
    throw isBroken(error) ? new LostConnectionError('The machine did not answer.') : error
  } finally {
    clearTimeout(timer)
  }
}

// Which hives this site can reach from which browser. The docs say the same: DOCS_URL/hive-api#from-https-pages.
import { isLoopback } from '@rbee/client'

/** For everybody who connects a machine */
export const BROWSERS =
  'Chrome and Edge let this site reach your own computer and other machines on your network, after they ask you. ' +
  'Firefox lets it reach only the computer it runs on. Safari, and every browser on an iPhone or iPad, reaches neither.'

export type Unreachable = 'safari_blocked' | 'firefox_blocked' | 'unreachable'

/**
 * Why a hive at `hiveUrl` didn't answer. A failed request doesn't say why, so this is the likely cause: WebKit refuses
 * plain HTTP from a page with HTTPS, and Firefox allows it for its own computer only.
 */
export function unreachableReason(
  hiveUrl: string,
  { userAgent, pageProtocol } = { userAgent: navigator.userAgent, pageProtocol: window.location.protocol },
): Unreachable {
  if (pageProtocol !== 'https:' || !hiveUrl.startsWith('http:')) return 'unreachable'
  const webkit = /iPad|iPhone|iPod/.test(userAgent) || /^((?!chrome|chromium|android|edg).)*safari/i.test(userAgent)
  if (webkit) return 'safari_blocked'
  return /firefox\//i.test(userAgent) && !isLoopback(hiveUrl) ? 'firefox_blocked' : 'unreachable'
}

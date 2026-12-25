import { expect, it } from 'vitest'
import { unreachableReason } from './reach'

const CHROME = 'Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/142.0.0.0 Safari/537.36'
const FIREFOX = 'Mozilla/5.0 (X11; Linux x86_64; rv:140.0) Gecko/20100101 Firefox/140.0'
const SAFARI =
  'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/18.0 Safari/605.1.15'
const IPHONE_CHROME =
  'Mozilla/5.0 (iPhone; CPU iPhone OS 18_0 like Mac OS X) AppleWebKit/605.1.15 CriOS/142.0 Mobile/15E148 Safari/604.1'
const HERE = 'http://localhost:7835'
const OTHER = 'http://192.168.1.40:7835'

it.each([
  [CHROME, HERE, 'unreachable'],
  [CHROME, OTHER, 'unreachable'],
  [FIREFOX, HERE, 'unreachable'],
  [FIREFOX, OTHER, 'firefox_blocked'],
  [SAFARI, HERE, 'safari_blocked'],
  [IPHONE_CHROME, OTHER, 'safari_blocked'],
  [SAFARI, 'https://hive.example', 'unreachable'],
])('tells why %s does not reach %s', (userAgent, hiveUrl, reason) => {
  expect(unreachableReason(hiveUrl, { userAgent, pageProtocol: 'https:' })).toBe(reason)
  expect(unreachableReason(hiveUrl, { userAgent, pageProtocol: 'http:' })).toBe('unreachable')
})

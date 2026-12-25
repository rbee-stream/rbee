import { PROTOCOL, PROTOCOL_HEADER } from './generated'

/** For tests that stand in for a hive or queen: `fetch` with the protocol on every answer. */
export const answering =
  (fetch: (url: string, init?: RequestInit) => Promise<Response>, protocol = (): number => PROTOCOL) =>
  async (url: string, init?: RequestInit) => {
    const res = await fetch(url, init)
    res.headers.set(PROTOCOL_HEADER, String(protocol()))
    return res
  }

// A hive for the tests: a real HTTP server that answers with the fixtures.
import { readFileSync } from 'node:fs'
import { createServer, type IncomingMessage, type ServerResponse } from 'node:http'
import type { AddressInfo } from 'node:net'
import { PROTOCOL, PROTOCOL_HEADER } from './generated'

export function fixture<T = unknown>(name: string): T {
  return JSON.parse(readFileSync(new URL(`../fixtures/${name}.json`, import.meta.url), 'utf8')) as T
}

const events = fixture<Record<string, unknown>>('job_events')

/** The bytes a hive sends for an event with this data. */
export const eventStream = (data: unknown) => `data: ${JSON.stringify(data)}\n\n`

/** The bytes a hive sends for these events of job_events.json. */
export const jobStream = (...names: string[]) =>
  names.map((name, i) => `id: ${i + 1}\ndata: ${JSON.stringify(events[name])}\n\n`).join('')

export interface FakeHive {
  url: string
  /** "METHOD /path" of every request, in order. */
  requests: string[]
  /** Bodies of the POST requests. */
  posted: Record<string, unknown>[]
  close: () => Promise<void>
}

export type Answer = (res: ServerResponse, req: IncomingMessage) => void

/** `stream` answers GET .../stream; `on` answers other requests by "METHOD /path", before the defaults. */
export async function fakeHive(stream: Answer, on: Record<string, Answer> = {}): Promise<FakeHive> {
  const accepted = fixture<{ job_id: string }>('job_accepted')
  const requests: string[] = []
  const posted: Record<string, unknown>[] = []
  const server = createServer(async (req, res) => {
    let body = ''
    for await (const chunk of req) body += chunk
    const name = `${req.method} ${req.url}`
    requests.push(name)
    if (body) posted.push(JSON.parse(body))
    res.setHeader(PROTOCOL_HEADER, PROTOCOL)
    const answer = on[name]
    if (answer) answer(res, req)
    else if (name === 'POST /v1/jobs') res.end(JSON.stringify(accepted))
    else if (req.method === 'DELETE') res.end('{}')
    else stream(res, req)
  })
  await new Promise<void>((resolve) => server.listen(0, '127.0.0.1', resolve))
  return {
    url: `http://127.0.0.1:${(server.address() as AddressInfo).port}`,
    requests,
    posted,
    close: () =>
      new Promise((resolve) => {
        server.closeAllConnections()
        server.close(() => resolve())
      }),
  }
}

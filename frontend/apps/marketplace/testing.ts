// Hives for the tests of the components: what their machines tell and do, without a network.
import { answering } from '@rbee/client/fake-answer'
import hiveState from '@rbee/client/fixtures/hive_state.json'
import refusals from '@rbee/client/fixtures/refusals.json'
import { type HiveSnapshot, PROTOCOL } from '@rbee/client/generated'
import { vi } from 'vitest'

export const STATE = hiveState as HiveSnapshot
export const refuse = ({ status, body }: { status: number; body: object }) => Response.json(body, { status })

const encode = (data: unknown) => new TextEncoder().encode(`data: ${JSON.stringify(data)}\n\n`)
/** The data of an event stream, and how to go on with it */
function openStream(signal: AbortSignal | null | undefined, ...first: unknown[]) {
  let controller: ReadableStreamDefaultController<Uint8Array> | undefined
  const body = new ReadableStream<Uint8Array>({
    start(it) {
      controller = it
      for (const data of first) it.enqueue(encode(data))
    },
  })
  const drop = () => {
    controller?.error(new TypeError('network error'))
    controller = undefined
  }
  // As a browser does with an aborted request
  signal?.addEventListener('abort', drop)
  return { response: new Response(body), send: (data: unknown) => controller?.enqueue(encode(data)), drop }
}

export class FakeHive {
  online = true
  protocol: number = PROTOCOL
  /** The token it asks for, when it does */
  token: string | null = null
  /** In place of an answer to a request with this name, such as "GET /v1/capabilities" */
  answers: Record<string, () => Response> = {}
  /** "METHOD /path" of each request */
  requests: string[] = []
  operations: { operation: string; model?: string }[] = []
  /** The state streams that are open now */
  followers = 0
  private streams = new Set<ReturnType<typeof openStream>>()
  private jobs = new Map<string, ReturnType<typeof openStream>[]>()

  constructor(public state: HiveSnapshot) {}

  /** The state changes, and every page that follows it hears that. */
  tell(change: Partial<HiveSnapshot>) {
    this.state = { ...this.state, ...change }
    for (const stream of this.streams) stream.send(this.state)
  }

  goOffline() {
    this.online = false
    for (const stream of this.streams) stream.drop()
    this.dropJobs()
  }

  /** The connections of the pages that follow a job break. */
  dropJobs() {
    for (const stream of [...this.jobs.values()].flat()) stream.drop()
  }

  /** An event of the job that the last request with this operation started */
  job(operation: string, event: object) {
    for (const stream of this.jobs.get(operation) ?? []) stream.send(event)
  }

  async answer(name: string, init: RequestInit): Promise<Response> {
    if (!this.online) throw new TypeError('no connection')
    this.requests.push(name)
    const other = this.answers[name]
    if (other) return other()
    const path = name.split(' ')[1] ?? ''
    if (path === '/health') return new Response('ok')
    if (name === 'POST /v1/pair') {
      this.token = 'rbee_new'
      return Response.json({ token: this.token })
    }
    const sent = new Headers(init.headers).get('authorization')
    if (this.token && sent !== `Bearer ${this.token}`) {
      return refuse(sent ? refusals.invalid_token : refusals.pairing_required)
    }
    if (name === 'DELETE /v1/pair') return new Response(null, { status: 204 })
    if (path === '/v1/capabilities') return Response.json({ devices: this.state.devices })
    if (path === '/v1/state/stream') {
      const stream = openStream(init.signal, this.state)
      this.streams.add(stream)
      this.followers++
      init.signal?.addEventListener('abort', () => {
        this.followers--
        this.streams.delete(stream)
      })
      return stream.response
    }
    if (path === '/v1/jobs') {
      const operation = JSON.parse(String(init.body))
      this.operations.push(operation)
      this.jobs.set(operation.operation, [])
      return Response.json({ job_id: operation.operation })
    }
    if (init.method === 'DELETE') return Response.json({ state: 'cancelling' }, { status: 202 })
    const stream = openStream(init.signal)
    this.jobs.get(path.split('/')[3] ?? '')?.push(stream)
    return stream.response
  }
}

/** The machines on the list of this browser, each at http://<name>:7835. `vi.unstubAllGlobals()` takes them away. */
export function fakeHives<Name extends string>(...names: Name[]): Record<Name, FakeHive> {
  const hives = Object.fromEntries(names.map((name) => [name, new FakeHive(STATE)])) as Record<Name, FakeHive>
  const machines = names.map((name) => ({ id: name, name, url: `http://${name}:7835`, addedAt: '' }))
  const stored: Record<string, string> = { 'rbee.machines.v1': JSON.stringify(machines) }
  // Not jsdom's own: newer Node versions put an unusable localStorage in front of it.
  vi.stubGlobal('localStorage', {
    getItem: (key: string) => stored[key] ?? null,
    setItem: (key: string, value: string) => {
      stored[key] = value
    },
  })
  vi.stubGlobal('fetch', (url: string, init: RequestInit = {}) => {
    const { hostname, pathname } = new URL(url)
    const hive = hives[hostname as Name]
    return answering(
      () => hive.answer(`${init.method ?? 'GET'} ${pathname}`, init),
      () => hive.protocol,
    )(url)
  })
  return hives
}

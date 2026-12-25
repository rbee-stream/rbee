import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import { PROTOCOL } from './generated'
import {
  checkHealth,
  deleteModel,
  getDevices,
  normalizeHiveUrl,
  pairHive,
  spawnWorker,
  stopWorker,
  unpairHive,
} from './hive'
import {
  authHeaders,
  type HivePairingError,
  needsPairing,
  OtherVersionError,
  setHiveToken,
  takeTokenFromAddress,
} from './http'
import { type FakeHive, fakeHive, fixture, jobStream } from './testing'

const TOKENS = 'rbee.hiveTokens.v1'
let hive: FakeHive
let stored: Record<string, string>

beforeEach(() => {
  stored = {}
  const localStorage = {
    getItem: (key: string) => stored[key] ?? null,
    setItem: (key: string, value: string) => {
      stored[key] = value
    },
  }
  vi.stubGlobal('window', { localStorage })
})
afterEach(async () => {
  vi.unstubAllGlobals()
  await hive?.close()
})

describe('normalizeHiveUrl', () => {
  it.each([
    ['192.168.1.40', 'http://192.168.1.40:7835'],
    ['http://gpu-box', 'http://gpu-box:7835'],
    ['http://localhost:7835/', 'http://localhost:7835'],
    ['host:80', 'http://host:80'],
    ['http://host:80', 'http://host:80'],
    ['[::1]', 'http://[::1]:7835'],
    ['https://hive.example.com', 'https://hive.example.com'],
    ['https://hive.example.com:443', 'https://hive.example.com:443'],
    ['https://example.com/gpu/', 'https://example.com/gpu'],
    ['gpu-box/hive', 'http://gpu-box:7835/hive'],
    ['http://gpu-box:7835/?tab=models#top', 'http://gpu-box:7835'],
    ['  gpu-box  ', 'http://gpu-box:7835'],
    ['my gpu box', null],
    ['http://', null],
    ['host:port', null],
    ['', null],
  ])('%j is %j', (input, url) => {
    expect(normalizeHiveUrl(input)).toBe(url)
  })
})

describe('a page with HTTPS', () => {
  const asked = async (protocol: string, url: string) => {
    const inits: RequestInit[] = []
    vi.stubGlobal('window', { localStorage: window.localStorage, location: { protocol } })
    vi.stubGlobal('fetch', async (_: string, init: RequestInit) => {
      inits.push(init)
      return new Response('ok')
    })
    await checkHealth(url)
    await getDevices(url).catch(() => {})
    return inits.map((init) => (init as { targetAddressSpace?: string }).targetAddressSpace)
  }

  it.each(['http://192.168.1.40:7835', 'http://gpu-box:7835', 'http://box.tail1234.ts.net:7835'])(
    'tells the browser that %s is on the local network',
    async (url) => {
      expect(await asked('https:', url)).toEqual(['local', 'local'])
      expect(await asked('http:', url)).toEqual([undefined, undefined])
    },
  )

  it.each(['http://localhost:7835', 'http://127.0.0.1:7835', 'http://[::1]:7835', 'https://hive.example.com'])(
    'needs nothing for %s',
    async (url) => {
      expect(await asked('https:', url)).toEqual([undefined, undefined])
    },
  )
})

describe('the token in the address of a page', () => {
  it('is used for its own hive in this tab, until a pairing gives another', async () => {
    hive = await fakeHive((res) => res.end('{"token":"new"}'))
    const origin = hive.url
    const session: Record<string, string> = {}
    const replaceState = vi.fn()
    vi.stubGlobal('window', {
      localStorage: window.localStorage,
      sessionStorage: {
        getItem: (key: string) => session[key] ?? null,
        setItem: (key: string, value: string) => {
          session[key] = value
        },
      },
      location: { origin, pathname: '/', search: '?tab=1', hash: '#token=a%2Bb' },
      history: { replaceState },
    })
    stored[TOKENS] = JSON.stringify({ [origin]: 'old' })

    takeTokenFromAddress()
    expect(replaceState).toHaveBeenCalledWith(null, '', '/?tab=1')
    expect(authHeaders(origin)).toEqual({ Authorization: 'Bearer a+b' })
    expect(authHeaders('http://other:7835')).toEqual({})
    expect(stored[TOKENS]).not.toContain('a+b')

    await pairHive(origin, 'ABCD-EFGH')
    expect(authHeaders(origin)).toEqual({ Authorization: 'Bearer new' })
  })
})

describe('models', () => {
  it('that cannot be deleted give the reason', async () => {
    hive = await fakeHive((res) => res.end(jobStream('failed')))
    await expect(deleteModel(hive.url, 'nobody/missing')).rejects.toThrow('is not on this machine')
    expect(hive.posted).toMatchObject([{ operation: 'model_delete', id: 'nobody/missing' }])
  })
})

describe('workers', () => {
  it('are started without a device, which the hive chooses', async () => {
    hive = await fakeHive(() => {})
    await spawnWorker(hive.url, 'org/repo')
    expect(hive.posted).toEqual([{ operation: 'worker_spawn', model: 'org/repo' }])
  })

  it('are stopped by name', async () => {
    hive = await fakeHive((res) => res.end(jobStream('done')))
    await stopWorker(hive.url, 'cpu0-02be')
    expect(hive.posted).toEqual([{ operation: 'worker_stop', worker_id: 'cpu0-02be' }])
  })
})

describe('pairing', () => {
  const refusals = fixture<Record<string, { status: number; body: { message: string } }>>('refusals')
  const refused = async (name: string) => {
    const { status, body } = refusals[name] as { status: number; body: unknown }
    hive = await fakeHive((res) => void res.writeHead(status).end(JSON.stringify(body)))
    stored[TOKENS] = JSON.stringify({ [hive.url]: 'old', 'http://other:7835': 'kept' })
    return (await getDevices(hive.url).catch((error) => error)) as HivePairingError
  }

  it.each(['pairing_required', 'token_required'])('is needed when the hive wants it: %s', async (name) => {
    const error = await refused(name)
    expect([error.reason, needsPairing(error)]).toEqual(['pairing_required', true])
  })

  it('is needed again when the hive dropped the token, which is forgotten', async () => {
    const error = await refused('invalid_token')
    expect([error.reason, needsPairing(error)]).toEqual(['invalid_token', true])
    expect(JSON.parse(stored[TOKENS] ?? '')).toEqual({ 'http://other:7835': 'kept' })
  })

  it('keeps the token of a pairing that came before the refusal of the old one', async () => {
    const { status, body } = refusals.invalid_token as { status: number; body: unknown }
    hive = await fakeHive((res) => {
      stored[TOKENS] = JSON.stringify({ [hive.url]: 'new' })
      res.writeHead(status).end(JSON.stringify(body))
    })
    stored[TOKENS] = JSON.stringify({ [hive.url]: 'old' })
    await expect(getDevices(hive.url)).rejects.toThrow('no longer recognises')
    expect(JSON.parse(stored[TOKENS])).toEqual({ [hive.url]: 'new' })
  })

  it('does not help a refused website', async () => {
    const website = await refused('origin_not_allowed')
    expect([website.reason, needsPairing(website)]).toEqual(['origin_not_allowed', false])
  })

  it('stores the token, and every request then carries it', async () => {
    const seen: (string | undefined)[] = []
    hive = await fakeHive(
      (res, req) => {
        seen.push(req.headers.authorization)
        res.end(JSON.stringify(fixture('capabilities')))
      },
      { 'POST /v1/pair': (res) => res.end(JSON.stringify(fixture('paired'))) },
    )
    await pairHive(hive.url, 'JX6H-3KY4')
    expect(hive.posted).toEqual([fixture('pair_request')])
    expect(JSON.parse(stored[TOKENS] ?? '')).toEqual({ [hive.url]: 'rbee_t' })
    await getDevices(hive.url)
    expect(seen).toEqual(['Bearer rbee_t'])
    expect(hive.requests.join()).not.toContain('rbee_t')
  })

  it.each(['blocked', 'full'])('lasts until the page is left when the storage of the browser is %s', async (state) => {
    const seen: (string | undefined)[] = []
    hive = await fakeHive(
      (res, req) => {
        seen.push(req.headers.authorization)
        res.end(JSON.stringify(fixture('capabilities')))
      },
      { 'POST /v1/pair': (res) => res.end(JSON.stringify(fixture('paired'))) },
    )
    const refuse = () => {
      throw new DOMException('no', state === 'full' ? 'QuotaExceededError' : 'SecurityError')
    }
    stored[TOKENS] = JSON.stringify({ [hive.url]: 'old', 'http://other:7835': 'kept' })
    const { getItem, setItem } = window.localStorage
    Object.assign(window.localStorage, { setItem: refuse, ...(state === 'blocked' && { getItem: refuse }) })
    await pairHive(hive.url, 'JX6H-3KY4')
    await getDevices(hive.url)
    expect(seen).toEqual(['Bearer rbee_t'])

    // Once there is room, the next change is stored with all of them.
    Object.assign(window.localStorage, { getItem, setItem })
    setHiveToken('http://new:7835', 'n')
    const others = state === 'full' ? { 'http://other:7835': 'kept' } : {}
    expect(JSON.parse(stored[TOKENS])).toEqual({ ...others, [hive.url]: 'rbee_t', 'http://new:7835': 'n' })
    stored[TOKENS] = '{}'
    expect(authHeaders(hive.url)).toEqual({})
  })

  it('ends on the hive first, and the token stays while the hive can not save that', async () => {
    let status = 500
    const seen: (string | undefined)[] = []
    hive = await fakeHive(() => {}, {
      'DELETE /v1/pair': (res, req) => {
        seen.push(req.headers.authorization)
        res.writeHead(status).end(status === 500 ? '{"error":"internal","message":"The disk is full"}' : undefined)
      },
    })
    const kept = { [hive.url]: 'mine', 'http://other:7835': 'kept' }
    stored[TOKENS] = JSON.stringify(kept)
    await expect(unpairHive(hive.url)).rejects.toThrow('The disk is full')
    expect(JSON.parse(stored[TOKENS])).toEqual(kept)
    status = 204
    await unpairHive(hive.url)
    expect(JSON.parse(stored[TOKENS])).toEqual({ 'http://other:7835': 'kept' })
    expect(seen).toEqual(['Bearer mine', 'Bearer mine'])
  })

  it('ends in this browser when the hive does not know the token or is not there', async () => {
    hive = await fakeHive(() => {}, { 'DELETE /v1/pair': (res) => void res.writeHead(401).end('{}') })
    for (const url of [hive.url, 'http://127.0.0.1:1']) {
      stored[TOKENS] = JSON.stringify({ [url]: 'mine' })
      await unpairHive(url)
      expect(JSON.parse(stored[TOKENS])).toEqual({})
    }
  })

  it('does not forget the token of a pairing that came during the end of the last one', async () => {
    hive = await fakeHive(() => {}, {
      'DELETE /v1/pair': (res) => {
        stored[TOKENS] = JSON.stringify({ [hive.url]: 'new' })
        res.writeHead(204).end()
      },
    })
    stored[TOKENS] = JSON.stringify({ [hive.url]: 'mine' })
    await unpairHive(hive.url)
    expect(JSON.parse(stored[TOKENS])).toEqual({ [hive.url]: 'new' })
  })
})

describe('the protocol', () => {
  const versioned = async (protocol: number, version: string) => {
    const sent: unknown[] = []
    hive = await fakeHive((res, req) => {
      sent.push(req.headers['x-rbee-protocol'])
      res.setHeader('x-rbee-protocol', protocol).setHeader('x-rbee-version', version)
      if (req.url === '/health') return void res.end('ok')
      // Fields that this page does not know
      res.end('{"gpus":[]}')
    })
    return sent
  }

  it.each([
    [PROTOCOL - 1, '0.1.9', 'This machine has rbee 0.1.9. That is too old for this page. Install the newest version'],
    [PROTOCOL + 1, '0.9.0', 'This machine has rbee 0.9.0. That is newer than this page. Load the page again.'],
  ])('%i is not ours, so the error says which side to update', async (protocol, version, message) => {
    const sent = await versioned(protocol, version)
    const error = await getDevices(hive.url).catch((error) => error)
    expect(error).toBeInstanceOf(OtherVersionError)
    expect(error.message).toContain(message)
    expect(sent).toEqual([String(PROTOCOL)])
    expect(await checkHealth(hive.url)).toBe(true)
  })

  it('is also checked before a refusal is read', async () => {
    hive = await fakeHive((res) => {
      res.setHeader('x-rbee-protocol', PROTOCOL - 1)
      res.writeHead(400).end('{"error":"invalid_request","message":"no"}')
    })
    await expect(getDevices(hive.url)).rejects.toBeInstanceOf(OtherVersionError)
  })

  it('is on every answer of rbee, so one without it is of something else', async () => {
    hive = await fakeHive((res) => {
      res.removeHeader('x-rbee-protocol')
      res.writeHead(502).end('bad gateway')
    })
    await expect(getDevices(hive.url)).rejects.toThrow('Something else than rbee answers at this address (502).')
  })
})

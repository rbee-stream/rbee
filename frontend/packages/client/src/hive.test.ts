import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import {
  deleteModel,
  getDevices,
  type HiveDevice,
  listInstalledWorkers,
  listModels,
  listWorkers,
  normalizeHiveUrl,
  pairHive,
  spawnWorker,
  stopWorker,
} from './hive'
import { type HivePairingError, needsPairing } from './http'
import { type FakeHive, fakeHive, fixture, newStream, recorded } from './testing'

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

describe('models', () => {
  it('of a 0.1.1 hive are ready', async () => {
    hive = await fakeHive((res) => res.end(recorded('model_list')))
    expect(await listModels(hive.url)).toMatchObject([{ size: 397808192, state: 'ready' }])
    expect(hive.posted).toEqual([{ operation: 'model_list', hive_id: 'localhost' }])
  })

  it('of a new hive keep their state', async () => {
    const list = fixture<{ models: unknown[] }>('v0.2/model_list')
    const result = `data: ${JSON.stringify({ type: 'result', value: list })}\n\n`
    hive = await fakeHive((res) => res.end(result + newStream('done')))
    expect(await listModels(hive.url)).toEqual(list.models)
  })

  it('that cannot be deleted give the reason', async () => {
    hive = await fakeHive((res) => res.end(newStream('failed')))
    await expect(deleteModel(hive.url, 'nobody/missing')).rejects.toThrow('is not on this machine')
    expect(hive.posted).toMatchObject([{ operation: 'model_delete', id: 'nobody/missing' }])
  })
})

describe('starting a worker', () => {
  const spawnOn = async (devices: HiveDevice[]) => {
    hive = await fakeHive((res) => res.end(newStream('done')))
    await spawnWorker(hive.url, 'org/repo', devices)
    return hive.posted[0]
  }

  it('leaves the choice to a hive that names its backends', async () => {
    const { devices } = fixture<{ devices: HiveDevice[] }>('v0.2/capabilities')
    expect(await spawnOn(devices)).toEqual({ operation: 'worker_spawn', hive_id: 'localhost', model: 'org/repo' })
  })

  it('asks a 0.1.1 hive for cuda on its GPU', async () => {
    const { devices } = fixture<{ devices: HiveDevice[] }>('v0.1.1/capabilities')
    expect(await spawnOn(devices)).toMatchObject({ worker: 'cuda', device: 0 })
    await hive.close()
    expect(await spawnOn([{ ...devices[0], id: 'GPU-2' } as HiveDevice])).toMatchObject({ worker: 'cuda', device: 2 })
  })

  it('asks a 0.1.1 hive without a GPU for cpu', async () => {
    const { devices } = fixture<{ devices: HiveDevice[] }>('v0.1.1/capabilities')
    const cpu = devices.filter((device) => device.device_type === 'cpu')
    expect(await spawnOn(cpu)).toMatchObject({ worker: 'cpu', device: 0 })
  })
})

describe('workers of a new hive', () => {
  // A result as crates/jobs/tests/server.rs has it, with the value of a contract fixture
  const resultStream = (name: string) =>
    `id: 1\ndata: ${JSON.stringify({ type: 'result', value: fixture(name) })}\n\nid: 2\ndata: {"type":"done"}\n\n`

  it('come from the result of the job', async () => {
    hive = await fakeHive((res) => res.end(resultStream('v0.2/worker_process_list')))
    expect({ workers: await listWorkers(hive.url) }).toEqual(fixture('v0.2/worker_process_list'))
    await hive.close()
    hive = await fakeHive((res) => res.end(resultStream('v0.2/worker_list_installed')))
    expect({ workers: await listInstalledWorkers(hive.url) }).toEqual(fixture('v0.2/worker_list_installed'))
  })

  it('may be none', async () => {
    hive = await fakeHive((res) =>
      res.end('data: {"type":"result","value":{"workers":[]}}\n\ndata: {"type":"done"}\n\n'),
    )
    expect(await listWorkers(hive.url)).toEqual([])
  })
})

describe('workers of a 0.1.1 hive', () => {
  it('are read from its process list and stopped by process id', async () => {
    hive = await fakeHive((res) => res.end(recorded('worker_process_list')))
    const workers = await listWorkers(hive.url)
    expect(workers).toEqual([{ id: 'worker-cpu-8080', pid: 76, model: 'Qwen/Qwen2.5-0.5B-Instruct-GGUF' }])
    await stopWorker(hive.url, 76)
    expect(hive.posted[1]).toEqual({ operation: 'worker_process_delete', hive_id: 'localhost', pid: 76 })
  })

  it('that are installed are read from its log', async () => {
    hive = await fakeHive((res) => res.end(recorded('worker_list_installed')))
    expect(await listInstalledWorkers(hive.url)).toMatchObject([{ id: 'llm-worker-rbee-cpu-local-linux', size: 360 }])
  })
})

describe('pairing', () => {
  const refusals = fixture<Record<string, { status: number; body: { message: string } }>>('v0.2/refusals')
  const refused = async (name: string) => {
    const { status, body } = refusals[name] as { status: number; body: unknown }
    hive = await fakeHive((res) => void res.writeHead(status).end(JSON.stringify(body)))
    stored[TOKENS] = JSON.stringify({ [hive.url]: 'old', 'http://other:7835': 'kept' })
    return (await getDevices(hive.url).catch((error) => error)) as HivePairingError
  }

  it('is needed when the hive wants it', async () => {
    const error = await refused('pairing_required')
    expect([error.reason, needsPairing(error)]).toEqual(['pairing_required', true])
  })

  it('is needed again when the hive dropped the token, which is forgotten', async () => {
    const error = await refused('invalid_token')
    expect([error.reason, needsPairing(error)]).toEqual(['invalid_token', true])
    expect(JSON.parse(stored[TOKENS] ?? '')).toEqual({ 'http://other:7835': 'kept' })
  })

  it('does not help a refused website, nor a caller that needs the token of the hive', async () => {
    const website = await refused('origin_not_allowed')
    expect([website.reason, needsPairing(website)]).toEqual(['origin_not_allowed', false])
    await hive.close()
    const local = await refused('token_required')
    expect(local.message).toContain('requires RBEE_TOKEN')
    expect(needsPairing(local)).toBe(false)
  })

  it('stores the token, and every request then carries it', async () => {
    const seen: (string | undefined)[] = []
    hive = await fakeHive(
      (res, req) => {
        seen.push(req.headers.authorization)
        res.end(recorded('model_list'))
      },
      { 'POST /v1/pair': (res) => res.end('{"token":"rbee_t","token_type":"Bearer","hive_id":"gpu"}') },
    )
    await pairHive(hive.url, 'JX6H-3KY4')
    expect(JSON.parse(stored[TOKENS] ?? '')).toEqual({ [hive.url]: 'rbee_t' })
    await listModels(hive.url)
    expect(seen).toEqual(['Bearer rbee_t'])
    expect(hive.requests.join()).not.toContain('rbee_t')
  })
})

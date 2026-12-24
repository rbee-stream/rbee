import { afterEach, describe, expect, it, vi } from 'vitest'
import type { HiveOperation } from './generated'
import { runJob } from './jobs'
import { type Answer, type FakeHive, fakeHive, fixture, jobStream } from './testing'

const LIST: HiveOperation = { operation: 'model_list' }

const JOB = fixture<{ job_id: string }>('job_accepted').job_id
const LOST = 'Lost the connection to the machine.'

let hive: FakeHive
afterEach(async () => {
  vi.useRealTimers()
  await hive.close()
})

const run = async (stream: string | Answer) => {
  hive = await fakeHive(typeof stream === 'string' ? (res) => res.end(stream) : stream)
  const progress: [string, number | undefined][] = []
  const outcome = runJob(hive.url, LIST, (message, percent) => progress.push([message, percent]))
  return { outcome, progress }
}

describe('a hive', () => {
  it('succeeds with the value of its result event', async () => {
    const { outcome, progress } = await run(jobStream('progress', 'progress_percent', 'token', 'result', 'done'))
    expect(await outcome).toEqual({ end: 'done', value: fixture('worker_spawn') })
    expect(progress).toEqual([
      ['Checking the model', undefined],
      ['Downloading', 42.5],
    ])
  })

  it('fails with a code', async () => {
    const { outcome } = await run(jobStream('progress', 'failed'))
    expect(await outcome).toEqual({
      end: 'failed',
      code: 'not_found',
      message: "Model 'nobody/missing' is not on this machine.",
    })
  })

  it('that cancels a job nobody cancelled here has stopped it', async () => {
    const { outcome } = await run(jobStream('cancelled'))
    expect(await outcome).toMatchObject({ end: 'failed', code: 'unavailable' })
  })

  it('is lost after 30 s without a byte, and a comment is a byte', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    let beat = () => {}
    const { outcome, progress } = await run((res) => {
      res.write(jobStream('progress'))
      beat = () => res.write(`: alive\n\n${jobStream('progress')}`)
    })
    const ended = expect(outcome).rejects.toThrow(LOST)
    await vi.waitFor(() => expect(progress).toHaveLength(1))
    await vi.advanceTimersByTimeAsync(20_000)
    beat()
    await vi.waitFor(() => expect(progress).toHaveLength(2))
    await vi.advanceTimersByTimeAsync(29_000)
    beat()
    await vi.waitFor(() => expect(progress).toHaveLength(3))
    await vi.advanceTimersByTimeAsync(30_000)
    await ended
  })

  it('answers a bad request with a message', async () => {
    const { status, body } = fixture<Record<string, { status: number; body: unknown }>>('refusals').invalid_request as {
      status: number
      body: unknown
    }
    hive = await fakeHive(() => {}, {
      'POST /v1/jobs': (res) => res.writeHead(status).end(JSON.stringify(body)),
    })
    await expect(runJob(hive.url, { operation: 'model_dowload' } as unknown as HiveOperation)).rejects.toThrow(
      "Unknown operation 'model_dowload'.",
    )
  })
})

describe('the connection', () => {
  it('a stream without an end event is an error', async () => {
    const { outcome } = await run(jobStream('progress', 'result'))
    await expect(outcome).rejects.toThrow(LOST)
  })

  it('a stream that breaks is an error', async () => {
    const { outcome } = await run((res) => {
      res.write(jobStream('progress'))
      setTimeout(() => res.destroy(), 20)
    })
    await expect(outcome).rejects.toThrow(LOST)
  })

  it('a character split over two chunks stays whole', async () => {
    const bytes = Buffer.from(`data: ${JSON.stringify({ type: 'progress', message: 'Größe 模型' })}\r\n\r\n`)
    const { outcome, progress } = await run(async (res) => {
      for (const byte of bytes) {
        res.write(Buffer.from([byte]))
        await new Promise((resolve) => setImmediate(resolve))
      }
      res.end(jobStream('done'))
    })
    await outcome
    expect(progress).toEqual([['Größe 模型', undefined]])
  })
})

describe('cancelling', () => {
  it.each([
    ['cancelled', 202],
    // The work can fail before the cancel reaches it.
    ['failed', 202],
    ['failed', 404],
  ])('ends the job as the hive says: %s, %i', async (end, status) => {
    let finish = () => {}
    hive = await fakeHive(
      (res) => {
        res.write(jobStream('progress'))
        finish = () => res.end(jobStream(end))
      },
      {
        [`DELETE /v1/jobs/${JOB}`]: (res) => {
          res.writeHead(status).end('{}')
          finish()
        },
      },
    )
    const abort = new AbortController()
    const outcome = runJob(hive.url, LIST, () => abort.abort(), abort.signal)
    expect(await outcome).toMatchObject({ end })
    expect(hive.requests.filter((r) => r.startsWith('DELETE'))).toHaveLength(1)
  })

  it('before the job id arrives still sends DELETE', async () => {
    const abort = new AbortController()
    hive = await fakeHive(() => {}, {
      'POST /v1/jobs': (res) => {
        abort.abort()
        setTimeout(() => res.end(JSON.stringify(fixture('job_accepted'))), 20)
      },
    })
    expect(await runJob(hive.url, LIST, undefined, abort.signal)).toEqual({ end: 'cancelled' })
    expect(hive.requests).toEqual(['POST /v1/jobs', `DELETE /v1/jobs/${JOB}`])
  })

  it('says so when the machine refuses to', async () => {
    const abort = new AbortController()
    hive = await fakeHive((res) => void res.write(jobStream('progress')), {
      [`DELETE /v1/jobs/${JOB}`]: (res) => void res.writeHead(500).end('no'),
    })
    const outcome = runJob(hive.url, LIST, () => abort.abort(), abort.signal)
    await expect(outcome).rejects.toThrow('The machine did not cancel the job (500): no')
  })
})

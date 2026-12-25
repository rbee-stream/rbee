import { afterEach, describe, expect, it, vi } from 'vitest'
import type { HiveOperation } from './generated'
import { cancelJob, followJob, type OnProgress, startJob } from './jobs'
import { LostConnectionError } from './sse'
import { type Answer, type FakeHive, fakeHive, fixture, jobStream } from './testing'

const LIST: HiveOperation = { operation: 'model_list' }

const JOB = fixture<{ job_id: string }>('job_accepted').job_id
const LOST = 'Lost the connection to the machine.'

let hive: FakeHive
afterEach(async () => {
  vi.useRealTimers()
  await hive.close()
})

const runJob = async (operation: HiveOperation, onProgress?: OnProgress, signal?: AbortSignal) =>
  followJob(hive.url, await startJob(hive.url, operation), onProgress, signal)

const run = async (stream: string | Answer) => {
  hive = await fakeHive(typeof stream === 'string' ? (res) => res.end(stream) : stream)
  const progress: [string, number | undefined][] = []
  const outcome = runJob(LIST, (message, percent) => progress.push([message, percent]))
  return { outcome, progress }
}

describe('a hive', () => {
  it('succeeds, and tells its progress', async () => {
    const { outcome, progress } = await run(jobStream('progress', 'progress_percent', 'token', 'result', 'done'))
    expect(await outcome).toEqual({ end: 'done' })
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

  it('tells that somebody cancelled the job', async () => {
    const { outcome } = await run(jobStream('cancelled'))
    expect(await outcome).toEqual({ end: 'cancelled' })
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
    await expect(runJob({ operation: 'model_dowload' } as unknown as HiveOperation)).rejects.toThrow(
      "Unknown operation 'model_dowload'.",
    )
  })
})

describe('the connection', () => {
  it.each([
    ['breaks', () => Promise.reject(new TypeError('Failed to fetch')), 0],
    [
      'does not answer in time',
      (signal: AbortSignal) =>
        new Promise((_, reject) => signal.addEventListener('abort', () => reject(signal.reason))),
      15_000,
    ],
  ])('that %s is lost, for the start of a job, its stream and its end', async (_, answer, wait) => {
    hive = await fakeHive(() => {})
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    vi.stubGlobal('fetch', (_: string, init: RequestInit) => answer(init.signal as AbortSignal))
    const asked = [startJob(hive.url, LIST), followJob(hive.url, JOB), cancelJob(hive.url, JOB)]
    const errors = Promise.all(asked.map((job) => job.catch((error: unknown) => error)))
    await vi.advanceTimersByTimeAsync(wait)
    for (const error of await errors) {
      expect(error).toBeInstanceOf(LostConnectionError)
      expect((error as Error).message).toBe('The machine did not answer.')
    }
    vi.unstubAllGlobals()
  })

  it('a stream without an end event is an error', async () => {
    const { outcome } = await run(jobStream('progress', 'result'))
    await expect(outcome).rejects.toThrow(LostConnectionError)
  })

  it('a stream that breaks is an error', async () => {
    const { outcome } = await run((res) => {
      res.write(jobStream('progress'))
      setTimeout(() => res.destroy(), 20)
    })
    await expect(outcome).rejects.toThrow(LostConnectionError)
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

describe('a job goes on', () => {
  /** A hive with a job that ends when it gets a DELETE, or not at all */
  const working = async (status = 202) => {
    let finish = () => {}
    let left = false
    hive = await fakeHive(
      (res) => {
        res.write(jobStream('progress'))
        res.on('close', () => {
          left = !res.writableFinished
        })
        finish = () => res.end(jobStream('cancelled'))
      },
      {
        [`DELETE /v1/jobs/${JOB}`]: (res) => {
          res.writeHead(status).end(status === 500 ? 'no' : '{}')
          if (status === 202) finish()
        },
      },
    )
    return { left: () => left }
  }

  it('when it is no longer followed', async () => {
    const { left } = await working()
    const leave = new AbortController()
    await expect(runJob(LIST, () => leave.abort(), leave.signal)).rejects.toThrow()
    await vi.waitFor(() => expect(left()).toBe(true))
    expect(hive.requests).toEqual(['POST /v1/jobs', `GET /v1/jobs/${JOB}/stream`])
  })

  it('when following stops before its id arrives', async () => {
    const leave = new AbortController()
    hive = await fakeHive(() => {}, {
      'POST /v1/jobs': (res) => {
        leave.abort()
        res.end(JSON.stringify(fixture('job_accepted')))
      },
    })
    await expect(runJob(LIST, undefined, leave.signal)).rejects.toThrow()
    expect(hive.requests).toEqual(['POST /v1/jobs'])
  })

  it('until it is cancelled', async () => {
    await working()
    const outcome = followJob(hive.url, JOB, () => void cancelJob(hive.url, JOB))
    expect(await outcome).toEqual({ end: 'cancelled' })
    expect(hive.requests.filter((r) => r.startsWith('DELETE'))).toHaveLength(1)
  })

  it('when the machine refuses to cancel it, which is an error; one that it does not know has ended', async () => {
    await working(500)
    await expect(cancelJob(hive.url, JOB)).rejects.toThrow('The machine did not cancel the job (500): no')
    await hive.close()
    await working(404)
    await cancelJob(hive.url, JOB)
  })
})

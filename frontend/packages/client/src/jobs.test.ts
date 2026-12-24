import { afterEach, describe, expect, it, vi } from 'vitest'
import { type JobRequest, runJob } from './jobs'
import { type Answer, type FakeHive, fakeHive, fixture, newStream, recorded } from './testing'

const LIST: JobRequest = { operation: 'model_list', hive_id: 'localhost' }

const JOB = fixture<{ job_id: string }>('v0.2/job_accepted').job_id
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

describe('a 0.1.1 hive', () => {
  it('succeeds with the value of its data event and readable progress', async () => {
    const { outcome, progress } = await run(recorded('model_list'))
    const { value } = (await outcome) as { value: { models: { id: string }[] } }
    expect(value.models.map((m) => m.id)).toEqual(['Qwen/Qwen2.5-0.5B-Instruct-GGUF'])
    expect(progress).toContainEqual(['Found 1 model(s)', undefined])
    expect(progress.map(([line]) => line).join('\n')).not.toMatch(/::|\[0m/)
  })

  it('succeeds without a value', async () => {
    const { outcome } = await run(recorded('worker_spawn'))
    expect(await outcome).toEqual({ end: 'done', value: undefined })
  })

  it('fails with the message of the hive', async () => {
    const { outcome } = await run(recorded('worker_spawn_failed'))
    expect(await outcome).toEqual({
      end: 'failed',
      message: "Model 'nobody/missing' is not downloaded on this machine. Download it first (model_download).",
    })
  })

  it('does not take an unknown job for a success', async () => {
    const { outcome } = await run(recorded('unknown_job'))
    expect(await outcome).toMatchObject({ end: 'failed', code: 'not_found' })
  })

  it('may stay silent for as long as it wants', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    const [first, ...rest] = recorded('worker_spawn').split('\n\n')
    let finish = () => {}
    const { outcome, progress } = await run((res) => {
      res.write(`${first}\n\n`)
      finish = () => res.end(rest.join('\n\n'))
    })
    await vi.waitFor(() => expect(progress).toHaveLength(1))
    await vi.advanceTimersByTimeAsync(600_000)
    finish()
    expect(await outcome).toMatchObject({ end: 'done' })
  })
})

describe('a new hive', () => {
  it('succeeds with the value of its result event', async () => {
    const { outcome, progress } = await run(newStream('progress', 'progress_percent', 'token', 'result', 'done'))
    expect(await outcome).toEqual({ end: 'done', value: fixture('v0.2/worker_spawn') })
    expect(progress).toEqual([
      ['Checking the model', undefined],
      ['Downloading', 42.5],
    ])
  })

  it('fails with a code', async () => {
    const { outcome } = await run(newStream('progress', 'failed'))
    expect(await outcome).toEqual({
      end: 'failed',
      code: 'not_found',
      message: "Model 'nobody/missing' is not on this machine.",
    })
  })

  it('that cancels a job nobody cancelled here has stopped it', async () => {
    const { outcome } = await run(newStream('cancelled'))
    expect(await outcome).toMatchObject({ end: 'failed', code: 'unavailable' })
  })

  it('is lost after 30 s without a byte, and a comment is a byte', async () => {
    vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout'] })
    let beat = () => {}
    const { outcome, progress } = await run((res) => {
      res.write(newStream('progress'))
      beat = () => res.write(`: alive\n\n${newStream('progress')}`)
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
    const { status, body } = fixture<Record<string, { status: number; body: unknown }>>('v0.2/refusals')
      .invalid_request as { status: number; body: unknown }
    hive = await fakeHive(() => {}, {
      'POST /v1/jobs': (res) => res.writeHead(status).end(JSON.stringify(body)),
    })
    await expect(runJob(hive.url, { operation: 'model_dowload' } as unknown as JobRequest)).rejects.toThrow(
      "Unknown operation 'model_dowload'.",
    )
  })
})

describe('the connection', () => {
  it.each([
    ['0.1.1', recorded('model_list').replace('data: [DONE]\n\n', '')],
    ['new', newStream('progress', 'result')],
  ])('a stream that a %s hive ends without an end event is an error', async (_, stream) => {
    const { outcome } = await run(stream)
    await expect(outcome).rejects.toThrow(LOST)
  })

  it('a stream that breaks is an error', async () => {
    const { outcome } = await run((res) => {
      res.write(newStream('progress'))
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
      res.end(newStream('done'))
    })
    await outcome
    expect(progress).toEqual([['Größe 模型', undefined]])
  })
})

describe('cancelling', () => {
  it.each([
    ['0.1.1', recorded('worker_install_cancelled')],
    ['new', newStream('progress', 'cancelled')],
  ])('a %s hive ends the job as cancelled', async (_, stream) => {
    const [first, ...rest] = stream.split('\n\n')
    let finish = () => {}
    hive = await fakeHive(
      (res) => {
        res.write(`${first}\n\n`)
        finish = () => res.end(rest.join('\n\n'))
      },
      {
        [`DELETE /v1/jobs/${JOB}`]: (res) => {
          res.writeHead(202).end('{"state":"cancelling"}')
          finish()
        },
      },
    )
    const abort = new AbortController()
    const outcome = runJob(hive.url, LIST, () => abort.abort(), abort.signal)
    expect(await outcome).toEqual({ end: 'cancelled' })
    expect(hive.requests.filter((r) => r.startsWith('DELETE'))).toHaveLength(1)
  })

  const COPY_CANCELLED = 'data: [ERROR] Copy cancelled by user\n\n'
  it.each([
    ['0.1.1 hive that took the cancel, so it is cancelled', COPY_CANCELLED, 202, 'cancelled'],
    ['0.1.1 hive where the job had ended before, so it failed', COPY_CANCELLED, 404, 'failed'],
    ['new hive, so it failed', newStream('failed'), 202, 'failed'],
  ])('ends with an error from a %s', async (_, last, status, end) => {
    let finish = () => {}
    hive = await fakeHive(
      (res) => {
        res.write('data: Copying to model cache...\n\n')
        finish = () => res.end(last)
      },
      {
        [`DELETE /v1/jobs/${JOB}`]: (res) => {
          // The stream may end before the answer to the DELETE is here.
          finish()
          setTimeout(() => res.writeHead(status).end('{}'), 20)
        },
      },
    )
    const abort = new AbortController()
    expect(await runJob(hive.url, LIST, () => abort.abort(), abort.signal)).toMatchObject({ end })
  })

  it('before the job id arrives still sends DELETE', async () => {
    const abort = new AbortController()
    hive = await fakeHive(() => {}, {
      'POST /v1/jobs': (res) => {
        abort.abort()
        setTimeout(() => res.end(JSON.stringify(fixture('v0.2/job_accepted'))), 20)
      },
    })
    expect(await runJob(hive.url, LIST, undefined, abort.signal)).toEqual({ end: 'cancelled' })
    expect(hive.requests).toEqual(['POST /v1/jobs', `DELETE /v1/jobs/${JOB}`])
  })

  it('says so when the machine refuses to', async () => {
    const abort = new AbortController()
    hive = await fakeHive((res) => void res.write(newStream('progress')), {
      [`DELETE /v1/jobs/${JOB}`]: (res) => void res.writeHead(500).end('no'),
    })
    const outcome = runJob(hive.url, LIST, () => abort.abort(), abort.signal)
    await expect(outcome).rejects.toThrow('The machine did not cancel the job (500): no')
  })
})

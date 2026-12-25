import { PULSE_MS } from './generated'

/** The machine went silent or away. Work that it had accepted can go on. */
export class LostConnectionError extends Error {
  constructor() {
    super('Lost the connection to the machine.')
    this.name = 'LostConnectionError'
  }
}

const SILENCE_MS = 3 * PULSE_MS

/**
 * The data of the events of a server-sent event stream, and null for a comment line, until the server closes it.
 * When no byte arrives for 30 s, the connection counts as lost.
 */
export async function* readEvents(body: ReadableStream<Uint8Array>): AsyncGenerator<string | null> {
  const reader = body.getReader()
  const decoder = new TextDecoder()
  let unread = ''
  let data: string[] = []
  try {
    while (true) {
      const { done, value } = await inTime(reader.read())
      if (done) return
      const lines = (unread + decoder.decode(value, { stream: true })).split('\n')
      unread = lines.pop() ?? ''
      for (const raw of lines) {
        const line = raw.replace(/\r$/, '')
        if (line === '') {
          if (data.length > 0) yield data.join('\n')
          data = []
          continue
        }
        const colon = line.indexOf(':')
        const field = colon < 0 ? line : line.slice(0, colon)
        const text = colon < 0 ? '' : line.slice(colon + 1).replace(/^ /, '')
        if (field === '') yield null
        else if (field === 'data') data.push(text)
      }
    }
  } finally {
    reader.cancel().catch(() => {})
  }
}

async function inTime<T>(read: Promise<T>): Promise<T> {
  let timer: ReturnType<typeof setTimeout> | undefined
  const silence = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new LostConnectionError()), SILENCE_MS)
  })
  try {
    return await Promise.race([read, silence])
  } finally {
    clearTimeout(timer)
  }
}

export const LOST_CONNECTION = 'Lost the connection to the machine.'

export interface SseEvent {
  /** The event's name, 'message' when it has none, or 'comment' for a comment line. */
  type: string
  data: string
}

/**
 * The events of a server-sent event stream, until the server closes it. `silenceMs` is asked before every read:
 * when no byte arrives for that long, the connection counts as lost.
 */
export async function* readEvents(body: ReadableStream<Uint8Array>, silenceMs: () => number): AsyncGenerator<SseEvent> {
  const reader = body.getReader()
  const decoder = new TextDecoder()
  let unread = ''
  let type = 'message'
  let data: string[] = []
  try {
    while (true) {
      const { done, value } = await within(reader.read(), silenceMs())
      if (done) return
      const lines = (unread + decoder.decode(value, { stream: true })).split('\n')
      unread = lines.pop() ?? ''
      for (const raw of lines) {
        const line = raw.replace(/\r$/, '')
        if (line === '') {
          if (data.length > 0) yield { type, data: data.join('\n') }
          type = 'message'
          data = []
          continue
        }
        const colon = line.indexOf(':')
        const field = colon < 0 ? line : line.slice(0, colon)
        const text = colon < 0 ? '' : line.slice(colon + 1).replace(/^ /, '')
        if (field === '') yield { type: 'comment', data: text }
        else if (field === 'event') type = text
        else if (field === 'data') data.push(text)
      }
    }
  } finally {
    reader.cancel().catch(() => {})
  }
}

async function within<T>(read: Promise<T>, ms: number): Promise<T> {
  if (ms === Number.POSITIVE_INFINITY) return read
  let timer: ReturnType<typeof setTimeout> | undefined
  const silence = new Promise<never>((_, reject) => {
    timer = setTimeout(() => reject(new Error(LOST_CONNECTION)), ms)
  })
  try {
    return await Promise.race([read, silence])
  } finally {
    clearTimeout(timer)
  }
}

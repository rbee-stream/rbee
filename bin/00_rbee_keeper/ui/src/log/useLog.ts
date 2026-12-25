import { useCallback, useEffect, useState } from 'react'
import { events, type LogLine } from '@/generated/bindings'

const MAX_LINES = 500

export interface Log {
  /** The last lines, newest first */
  lines: LogLine[]
  /** How many came in all */
  count: number
}

const EMPTY: Log = { lines: [], count: 0 }

/** The log of this app since its window opened. It is only in memory. */
export function useLog() {
  const [log, setLog] = useState(EMPTY)
  useEffect(() => {
    const listening = events.logLine.listen(({ payload }) =>
      setLog(({ lines, count }) => ({ lines: [payload, ...lines.slice(0, MAX_LINES - 1)], count: count + 1 })),
    )
    return () => void listening.then((stop) => stop())
  }, [])
  const clear = useCallback(() => setLog(EMPTY), [])
  return { log, clear }
}

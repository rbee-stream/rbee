import { useEffect, useRef } from 'react'

/** Gives the signal that ends the following of jobs when the user leaves the page. The jobs go on. */
export function useFollowing(): () => AbortSignal {
  const page = useRef(new AbortController())
  useEffect(() => {
    // React can run an effect twice in development.
    if (page.current.signal.aborted) page.current = new AbortController()
    return () => page.current.abort()
  }, [])
  return () => page.current.signal
}

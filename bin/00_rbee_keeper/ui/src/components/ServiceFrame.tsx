import type { ThemeMessage } from '@rbee/ui/utils/keeper-theme'
import { useCallback, useEffect, useRef } from 'react'

/** The web page of a queen or hive, which follows the keeper's theme. */
export function ServiceFrame({ src, title }: { src: string; title: string }) {
  const frame = useRef<HTMLIFrameElement>(null)

  // The class on the root is the theme that shows: ThemeToggle sets it without telling the ThemeProvider.
  const postTheme = useCallback(() => {
    const theme = document.documentElement.classList.contains('dark') ? 'dark' : 'light'
    const message: ThemeMessage = { type: 'theme', theme }
    frame.current?.contentWindow?.postMessage(message, new URL(src).origin)
  }, [src])

  useEffect(() => {
    const observer = new MutationObserver(postTheme)
    observer.observe(document.documentElement, { attributeFilter: ['class'] })
    return () => observer.disconnect()
  }, [postTheme])

  return (
    <iframe
      ref={frame}
      src={src}
      onLoad={postTheme}
      className="w-full h-full border-0"
      title={title}
      sandbox="allow-same-origin allow-scripts allow-forms allow-popups"
    />
  )
}

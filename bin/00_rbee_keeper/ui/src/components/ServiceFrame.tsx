import type { ThemeMessage } from '@rbee/ui/utils/keeper-theme'
import { onThemeChange, shownTheme } from '@rbee/ui/utils/theme'
import { useCallback, useEffect, useRef } from 'react'

/** The web page of a queen or hive, which follows the keeper's theme. */
export function ServiceFrame({ src, title }: { src: string; title: string }) {
  const frame = useRef<HTMLIFrameElement>(null)

  const postTheme = useCallback(() => {
    const message: ThemeMessage = { type: 'theme', theme: shownTheme() }
    frame.current?.contentWindow?.postMessage(message, new URL(src).origin)
  }, [src])

  useEffect(() => onThemeChange(postTheme), [postTheme])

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

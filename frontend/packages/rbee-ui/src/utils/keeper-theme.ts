// The keeper shows the queen and hive pages in frames and posts them its theme. Who may have them in a frame is decided
// by the queen and the hive (frame-ancestors in crates/daemon/src/access.rs).
import { chooseTheme, isTheme, type Theme } from './theme'

export interface ThemeMessage {
  type: 'theme'
  theme: Theme
}

/** Take over the theme of the keeper whose frame this page is in, and keep it for the next load. */
export function followKeeperTheme() {
  window.addEventListener('message', ({ source, data }: MessageEvent<ThemeMessage | null>) => {
    if (window.parent === window || source !== window.parent || data?.type !== 'theme') return
    if (isTheme(data.theme)) chooseTheme(data.theme)
  })
}

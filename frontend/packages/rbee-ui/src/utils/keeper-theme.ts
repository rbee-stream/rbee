// The keeper shows the queen and hive pages in frames and posts them its theme. Who may have them in a frame is decided
// by the queen and the hive (frame-ancestors in crates/daemon/src/access.rs).

export interface ThemeMessage {
  type: 'theme'
  theme: 'light' | 'dark'
}

/** Take over the theme of the keeper whose frame this page is in, and keep it for the next load. */
export function followKeeperTheme() {
  window.addEventListener('message', ({ source, data }: MessageEvent<ThemeMessage | null>) => {
    if (window.parent === window || source !== window.parent || data?.type !== 'theme') return
    if (data.theme !== 'light' && data.theme !== 'dark') return
    document.documentElement.classList.remove('light', 'dark')
    document.documentElement.classList.add(data.theme)
    localStorage.setItem('theme', data.theme)
  })
}

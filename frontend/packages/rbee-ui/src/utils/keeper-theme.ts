// The keeper shows the queen and hive pages in frames and posts them its theme.
const KEEPER_ORIGINS = [
  'http://localhost:7843',
  'tauri://localhost',
  'http://tauri.localhost',
  'https://tauri.localhost',
]

export interface ThemeMessage {
  type: 'theme'
  theme: 'light' | 'dark'
}

/** Take over the theme of the keeper whose frame this page is in, and keep it for the next load. */
export function followKeeperTheme() {
  window.addEventListener('message', ({ origin, data }: MessageEvent<ThemeMessage | null>) => {
    if (!KEEPER_ORIGINS.includes(origin) || data?.type !== 'theme') return
    if (data.theme !== 'light' && data.theme !== 'dark') return
    document.documentElement.classList.remove('light', 'dark')
    document.documentElement.classList.add(data.theme)
    localStorage.setItem('theme', data.theme)
  })
}

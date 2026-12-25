// The theme of a page: the class `light` or `dark` on its root, and under `theme` in localStorage the one that the user
// chose. The pages of the queen and the hive also read it in their index.html, before their first paint.

export type Theme = 'light' | 'dark'

export const isTheme = (value: unknown): value is Theme => value === 'light' || value === 'dark'

/** The theme that shows */
export const shownTheme = (): Theme => (document.documentElement.classList.contains('dark') ? 'dark' : 'light')

function show(theme: Theme) {
  document.documentElement.classList.remove('light', 'dark')
  document.documentElement.classList.add(theme)
}

/** Show a theme and keep it for the next load. */
export function chooseTheme(theme: Theme) {
  show(theme)
  localStorage.setItem('theme', theme)
}

/** Calls back when another theme shows. Gives the way to stop that. */
export function onThemeChange(callback: () => void) {
  const observer = new MutationObserver(callback)
  observer.observe(document.documentElement, { attributeFilter: ['class'] })
  return () => observer.disconnect()
}

/** Show the chosen theme, and as long as none is chosen that of the system. */
export function startTheme() {
  const system = window.matchMedia('(prefers-color-scheme: dark)')
  const follow = () => {
    const chosen = localStorage.getItem('theme')
    show(isTheme(chosen) ? chosen : system.matches ? 'dark' : 'light')
  }
  follow()
  system.addEventListener('change', follow)
}

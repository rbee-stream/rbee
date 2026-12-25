'use client'

import { IconButton } from '@rbee/ui/atoms/IconButton'
import { chooseTheme, onThemeChange, shownTheme, type Theme } from '@rbee/ui/utils/theme'
import { Moon, Sun } from 'lucide-react'
import { useSyncExternalStore } from 'react'

export interface ThemeToggleProps {
  /** For an app whose theme has another owner, such as next-themes */
  setTheme?: (theme: Theme) => void
}

export function ThemeToggle({ setTheme = chooseTheme }: ThemeToggleProps) {
  // A server does not know which theme will show.
  const theme = useSyncExternalStore(onThemeChange, shownTheme, () => undefined)
  const Icon = theme === 'light' ? Moon : Sun
  return (
    <IconButton
      onClick={() => setTheme(shownTheme() === 'dark' ? 'light' : 'dark')}
      aria-label="Toggle theme"
      title="Toggle theme"
    >
      <Icon className="size-5 transition-transform duration-300" aria-hidden />
    </IconButton>
  )
}

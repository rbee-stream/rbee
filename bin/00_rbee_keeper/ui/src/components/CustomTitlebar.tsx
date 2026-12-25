// The window has no decorations of the system: this bar moves, minimizes, maximizes and closes it.

import { Button } from '@rbee/ui/atoms'
import { BrandLogo } from '@rbee/ui/molecules'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { Minus, Square, X } from 'lucide-react'

export function CustomTitlebar() {
  return (
    <div
      data-tauri-drag-region
      className="h-10 bg-background border-b border-border flex items-center justify-between px-3 select-none"
    >
      <BrandLogo size="sm" />
      <div className="flex items-center gap-1">
        <Button variant="ghost" size="icon-sm" onClick={() => getCurrentWindow().minimize()} aria-label="Minimize">
          <Minus />
        </Button>
        <Button
          variant="ghost"
          size="icon-sm"
          onClick={() => getCurrentWindow().toggleMaximize()}
          aria-label="Maximize"
        >
          <Square className="h-3 w-3" />
        </Button>
        <Button
          variant="ghost"
          size="icon-sm"
          onClick={() => getCurrentWindow().close()}
          aria-label="Close"
          className="hover:bg-destructive hover:text-destructive-foreground"
        >
          <X />
        </Button>
      </div>
    </div>
  )
}

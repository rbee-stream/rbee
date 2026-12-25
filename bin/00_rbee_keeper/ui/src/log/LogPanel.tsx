// What the app did, newest first. Nothing scrolls by itself.

import { ScrollArea } from '@rbee/ui/atoms'
import { X } from 'lucide-react'
import type { Log } from './useLog'

const LEVEL_STYLES: Record<string, string> = {
  ERROR: 'bg-red-500/10 text-red-500',
  WARN: 'bg-yellow-500/10 text-yellow-500',
  INFO: 'bg-blue-500/10 text-blue-500',
}

const clock = (time: number) => new Date(time).toLocaleTimeString('en-US', { hourCycle: 'h23' })

interface LogPanelProps {
  log: Log
  onClear: () => void
  onClose: () => void
}

export function LogPanel({ log: { lines, count }, onClear, onClose }: LogPanelProps) {
  return (
    <div className="w-full h-full border-l border-border bg-background flex flex-col">
      <div className="flex items-center justify-between px-4 py-3 border-b border-border bg-background">
        <h2 className="text-sm font-semibold text-foreground">Log</h2>
        <button
          type="button"
          onClick={onClose}
          className="p-1 rounded hover:bg-muted transition-colors text-foreground"
          aria-label="Close log"
        >
          <X className="h-4 w-4" />
        </button>
      </div>

      <div className="flex-1 overflow-hidden">
        <ScrollArea className="h-full">
          <div className="p-2 overflow-x-hidden" role="log" aria-label="Log">
            {lines.length === 0 && (
              <div className="text-center text-sm text-muted-foreground py-8">Nothing happened yet</div>
            )}
            {lines.map(({ time, level, target, text }, index) => (
              <div
                key={count - index}
                className="p-2 rounded-md bg-muted/30 hover:bg-muted/50 transition-colors text-xs space-y-1 overflow-hidden"
              >
                <div className="flex items-center justify-between gap-2 min-w-0">
                  <span className="text-muted-foreground font-mono truncate">
                    {clock(time)} {target}
                  </span>
                  <span
                    className={`px-1.5 py-0.5 rounded text-xs font-mono font-semibold shrink-0 ${LEVEL_STYLES[level] ?? 'bg-muted text-muted-foreground'}`}
                  >
                    {level}
                  </span>
                </div>
                <div className="text-foreground whitespace-pre-wrap break-words overflow-wrap-anywhere font-mono leading-relaxed">
                  {text}
                </div>
              </div>
            ))}
          </div>
        </ScrollArea>
      </div>

      <div className="flex items-center justify-between px-4 py-2 border-t border-border text-xs text-muted-foreground">
        {lines.length} {lines.length === 1 ? 'line' : 'lines'}
        <button type="button" onClick={onClear} className="hover:text-foreground transition-colors">
          Clear
        </button>
      </div>
    </div>
  )
}

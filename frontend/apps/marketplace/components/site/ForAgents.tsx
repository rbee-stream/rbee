// Steer the Markdown that AI agents get for a page (lib/agent-markdown.ts).
import type React from 'react'

/** Shown only in the page's Markdown: instructions an agent needs that a person can see on screen. */
export function ForAgents({ children }: { children: React.ReactNode }) {
  return (
    <div hidden data-md="only">
      {children}
    </div>
  )
}

/** Left out of the page's Markdown: decoration, or controls that only work in a browser. */
export function ForHumans({ children }: { children: React.ReactNode }) {
  return (
    <div data-md="skip" className="contents">
      {children}
    </div>
  )
}

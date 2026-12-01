// Steer the Markdown that AI agents get for a page (scripts/build-markdown.mjs).
import type React from 'react'

/** Shown only in the page's Markdown: instructions an agent needs that a person can see on screen. */
export function ForAgents(_props: { children: React.ReactNode }) {
  return null
}

/** Left out of the page's Markdown: decoration, or content that only makes sense on screen. */
export function ForHumans({ children }: { children: React.ReactNode }) {
  return <>{children}</>
}

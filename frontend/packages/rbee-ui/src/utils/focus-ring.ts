/**
 * Unified focus ring utility for consistent focus states across all interactive atoms.
 *
 * Uses CSS variables from theme-tokens.css:
 * - --focus-ring-width
 * - --focus-ring-offset
 *
 * Apply to: Button, Input, Textarea, Select, Checkbox, Radio, Switch,
 *           Tabs.Trigger, MenuItem, Link, and any focusable element.
 */

export const focusRing =
  'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-ring focus-visible:ring-offset-2 focus-visible:ring-offset-background'

/**
 * Variant for destructive actions (uses destructive color instead of brand)
 */
export const focusRingDestructive =
  'focus-visible:outline-none focus-visible:ring-2 focus-visible:ring-destructive focus-visible:ring-offset-2 focus-visible:ring-offset-background'

/**
 * Brand-consistent link styling with amber underline and focus states
 * Apply to: Button link variant, NavLink, inline CTAs
 * Dark mode: default the accent colour, hover text-white with decoration-amber-400
 * Visited: uses brand 700 (#b45309) to communicate state
 */
export const brandLink =
  'text-[var(--accent)] underline underline-offset-2 decoration-amber-400 ' +
  'hover:text-white hover:decoration-amber-300 ' +
  'visited:text-[#b45309] ' +
  'focus-visible:outline-none ' +
  'focus-visible:ring-[var(--focus-ring-width)] ' +
  'focus-visible:ring-[var(--ring)] ' +
  'focus-visible:ring-offset-[var(--focus-ring-offset)] ' +
  'focus-visible:ring-offset-[var(--background)] ' +
  'transition-colors'

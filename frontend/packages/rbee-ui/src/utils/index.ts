import { type ClassValue, clsx } from 'clsx'
import { twMerge } from 'tailwind-merge'

/**
 * Utility function to merge Tailwind CSS classes with clsx
 */
export function cn(...inputs: ClassValue[]) {
  return twMerge(clsx(inputs))
}

// Re-export focus ring utilities
export { brandLink, focusRing, focusRingDestructive } from './focus-ring'
// Re-export utilities
export * from './iconMap'
export * from './parse-inline-markdown'
export { renderIcon } from './renderIcon'

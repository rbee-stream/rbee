'use client'

// shippibility directory badge, shown in the footer of the front page only.
import { usePathname } from 'next/navigation'

export function ShippibilityBadge() {
  if (usePathname() !== '/') return null
  return (
    <a
      href="https://shippibility.com/7ad62a7b-0247-40f7-94d2-4997df868075?ref=badge&utm_source=badge&utm_medium=embed"
      target="_blank"
      rel="noopener"
      className="mt-2 self-start"
    >
      {/* biome-ignore lint/performance/noImgElement: a remote SVG badge; next/image would only proxy it. */}
      <img
        src="https://shippibility.com/badge-directory/7ad62a7b-0247-40f7-94d2-4997df868075.svg?theme=dark"
        alt="rbee stream on shippibility"
        width={220}
        height={54}
      />
    </a>
  )
}

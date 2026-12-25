'use client'

import { Sparkles } from 'lucide-react'
import { useState } from 'react'

/** An image, with a placeholder when it does not load */
export function ImageWithFallback({ src, alt, className }: { src: string; alt: string; className: string }) {
  const [failed, setFailed] = useState(false)
  if (failed) {
    return (
      <div className="w-full h-full flex items-center justify-center bg-gradient-to-br from-primary/10 via-background to-muted">
        <Sparkles className="size-16 text-primary/30" />
      </div>
    )
  }
  return <img src={src} alt={alt} className={className} loading="lazy" onError={() => setFailed(true)} />
}

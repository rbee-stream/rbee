// next/image loader. OpenNext's /_next/image on Workers returns the original file at every width
// (it doesn't resize without an Images binding), so a 1 MB CivitAI original was sent even for a
// 150px thumbnail. CivitAI's CDN resizes by URL instead; everything else is already small at source.
import { civitaiImage } from './civitai-image'

export default function imageLoader({ src, width }: { src: string; width: number; quality?: number }): string {
  const resized = civitaiImage(src, width)
  if (resized !== src) return resized
  // Same file at every width; the parameter only keeps next/image's per-width URLs distinct.
  return `${src}${src.includes('?') ? '&' : '?'}w=${width}`
}

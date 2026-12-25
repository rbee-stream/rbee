// CivitAI image URLs carry their size as a path segment ("/original=true/" or "/width=450/");
// asking for a width gets a resized WebP from their CDN instead of the multi-megabyte original.
const CIVITAI_IMAGE = /^https:\/\/image(cache)?\.civitai\.com\//
const SIZE_SEGMENT = /\/(original=true|width=\d+)[^/]*\//

/**
 * Widths CivitAI's CDN resizes to reliably. It rounds other widths to buckets and, for some (828,
 * one of next/image's defaults), sends back the full original instead. 1200 is the cap: the gallery
 * shows images at most 800px wide.
 */
const WIDTHS = [450, 800, 1200] as const

/** CivitAI "images" can be videos; next/image rejects those with a 400. */
export const isVideo = (url: string) => /\.(mp4|webm|mov)(?:$|[?#])/i.test(url)

export function civitaiImage(url: string, width: number): string {
  if (!CIVITAI_IMAGE.test(url) || !SIZE_SEGMENT.test(url)) return url
  // Videos would come back as a still image; leave them as they are.
  if (isVideo(url)) return url
  const w = WIDTHS.find((bucket) => bucket >= width) ?? WIDTHS[WIDTHS.length - 1]
  return url.replace(SIZE_SEGMENT, `/width=${w},optimized=true/`)
}

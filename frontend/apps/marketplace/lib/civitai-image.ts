// CivitAI image URLs carry their size as a path segment ("/original=true/" or "/width=450/");
// asking for a width gets a resized WebP from their CDN instead of the multi-megabyte original.
const CIVITAI_IMAGE = /^https:\/\/image(cache)?\.civitai\.com\//
const SIZE_SEGMENT = /\/(original=true|width=\d+)[^/]*\//

export function civitaiImage(url: string, width: number): string {
  if (!CIVITAI_IMAGE.test(url) || !SIZE_SEGMENT.test(url)) return url
  // Videos would come back as a still image; leave them as they are.
  if (/\.(mp4|webm|mov)(?:$|[?#])/i.test(url)) return url
  return url.replace(SIZE_SEGMENT, `/width=${width},optimized=true/`)
}

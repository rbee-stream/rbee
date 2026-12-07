// Front-page artwork from public/home (generated with KREA2, pre-sized WebP).
// A plain <img>: next/image here would only add a proxy, since the site's image loader
// doesn't resize local files (see lib/image-loader.ts). The files are already sized per width.

type PhotoProps = {
  /** Base name in public/home, without the width suffix: "hero" → /home/hero-1536.webp. */
  name: string
  /** Widths the file exists in, smallest first. */
  widths: readonly number[]
  /** Intrinsic size of the largest file, to reserve space before it loads. */
  width: number
  height: number
  sizes: string
  className?: string
  /** Load first (above the fold) instead of lazily. */
  priority?: boolean
}

export function Photo({ name, widths, width, height, sizes, className, priority }: PhotoProps) {
  const src = (w: number) => `/home/${name}-${w}.webp`
  return (
    // biome-ignore lint/performance/noImgElement: pre-sized local WebP; see the note above.
    <img
      src={src(Math.max(...widths))}
      srcSet={widths.map((w) => `${src(w)} ${w}w`).join(', ')}
      sizes={sizes}
      width={width}
      height={height}
      alt=""
      decoding="async"
      loading={priority ? 'eager' : 'lazy'}
      fetchPriority={priority ? 'high' : 'auto'}
      {...(className ? { className } : {})}
    />
  )
}

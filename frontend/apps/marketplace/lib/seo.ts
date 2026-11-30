// Per-page title, description, canonical URL and share card, in one place.
// Share images are pre-rendered PNGs in public/og (see scripts/generate-og.mjs).
import type { Metadata } from 'next'

export const SITE = {
  name: 'rbee stream',
  url: 'https://rbee.stream',
  tagline: 'One AI cloud from every GPU you own',
  /** Home page title, also the fallback for pages without one. */
  homeTitle: 'rbee stream: one AI cloud from every GPU you own',
  description:
    'Open-source software that joins the GPUs in all your machines into one system with an OpenAI-compatible API. Mix NVIDIA, AMD, Apple Silicon and CPU. No Kubernetes.',
} as const

export type OgImage = 'default' | 'models' | 'model-text' | 'model-image' | 'workers' | 'connect'

const OG_ALT: Record<OgImage, string> = {
  default: 'rbee stream: one AI cloud from every GPU you own',
  models: 'rbee stream: chat, code and image models',
  'model-text': 'rbee stream: run this model on your own GPU',
  'model-image': 'rbee stream: generate images on your own GPU',
  workers: 'rbee stream: workers for every GPU',
  connect: 'rbee stream: connect a machine',
}

/** Cut text to a search-snippet length at a word boundary. */
export function snippet(text: string, max = 160): string {
  const clean = text.replace(/\s+/g, ' ').trim()
  if (clean.length <= max) return clean
  return `${clean.slice(0, clean.lastIndexOf(' ', max - 1)).replace(/[,;:.\s]+$/, '')}…`
}

export function pageMetadata({
  title,
  description,
  path,
  image = 'default',
  noindex = false,
  keepTemplate = false,
}: {
  /** Page title; the layout appends " · rbee stream". Pass `absolute` to skip that. */
  title: string | { absolute: string }
  description: string
  /** Path of the page's canonical URL, starting with "/". */
  path: string
  image?: OgImage
  noindex?: boolean
  /**
   * For layouts: a layout that sets a plain title stops the root's " · rbee stream" template
   * from reaching its child pages, so pass it on.
   */
  keepTemplate?: boolean
}): Metadata {
  const fullTitle = typeof title === 'string' ? `${title} · ${SITE.name}` : title.absolute
  const images = [{ url: `/og/${image}.png`, width: 1200, height: 630, alt: OG_ALT[image] }]
  return {
    title: keepTemplate ? { absolute: fullTitle, template: `%s · ${SITE.name}` } : title,
    description,
    alternates: { canonical: path },
    openGraph: {
      type: 'website',
      siteName: SITE.name,
      locale: 'en_US',
      url: path,
      title: fullTitle,
      description,
      images,
    },
    twitter: { card: 'summary_large_image', title: fullTitle, description, images },
    ...(noindex && { robots: { index: false, follow: true } }),
  }
}

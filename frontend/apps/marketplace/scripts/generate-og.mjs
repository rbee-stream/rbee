// Renders the site's share images and app icons into public/, so the Worker never has to.
// Run after changing a card's text or the brand: `pnpm og` (from apps/marketplace), then commit the PNGs.
// Generating these at request time would add @vercel/og's WebAssembly to the Worker bundle.
import { mkdir, readFile, writeFile } from 'node:fs/promises'
import { dirname, join } from 'node:path'
import { fileURLToPath } from 'node:url'
import { ImageResponse } from 'next/dist/compiled/@vercel/og/index.node.js'
import { createElement as h } from 'react'

const appDir = join(dirname(fileURLToPath(import.meta.url)), '..')
const publicDir = join(appDir, 'public')

// Geist is a dependency of @rbee/ui; the site's text uses it.
const geistDir = join(appDir, '../../packages/rbee-ui/node_modules/geist/dist/fonts/geist-sans')
const fonts = [
  { name: 'Geist', data: await readFile(join(geistDir, 'Geist-Regular.ttf')), weight: 400 },
  { name: 'Geist', data: await readFile(join(geistDir, 'Geist-SemiBold.ttf')), weight: 600 },
  { name: 'Geist', data: await readFile(join(geistDir, 'Geist-Bold.ttf')), weight: 700 },
]

const C = { bg: '#0b1220', card: '#141c2a', border: '#22304a', fg: '#f1f5f9', muted: '#a9b4c5', amber: '#f59e0b' }

// Same drawing as BeeMark in @rbee/ui/icons: a hive cell with a bee's wings, striped by two streams.
// `small` is the heavier cut for sizes under 25px.
const HEX = 'M44.8 25Q50 22 55.2 25L77.71 38Q82.91 41 82.91 47L82.91 73Q82.91 79 77.71 82L55.2 95Q50 98 44.8 95L22.29 82Q17.09 79 17.09 73L17.09 47Q17.09 41 22.29 38Z'
const MARK = {
  full: {
    wings: 'M50 38.5C38.87 44.12 26.56 43.36 16.99 40.43C6.95 37.36 0.34 29.93 2.18 23.88C4.03 17.83 13.68 15.37 23.72 18.44C33.28 21.36 43.91 27.62 50 38.5ZM50 38.5C56.09 27.62 66.72 21.36 76.28 18.44C86.32 15.37 95.97 17.83 97.82 23.88C99.66 29.93 93.05 37.36 83.01 40.43C73.44 43.36 61.13 44.12 50 38.5Z',
    streams: 'M17.09 48.5C19.83 49.65 22.58 50.8 25.32 51.61C28.06 52.43 30.8 52.9 33.55 52.9C36.29 52.9 39.03 52.43 41.77 51.61C44.52 50.8 47.26 49.65 50 48.5C52.74 47.35 55.48 46.2 58.23 45.39C60.97 44.57 63.71 44.1 66.45 44.1C69.2 44.1 71.94 44.57 74.68 45.39C77.42 46.2 80.17 47.35 82.91 48.5M17.09 71.5C19.83 72.65 22.58 73.8 25.32 74.61C28.06 75.43 30.8 75.9 33.55 75.9C36.29 75.9 39.03 75.43 41.77 74.61C44.52 73.8 47.26 72.65 50 71.5C52.74 70.35 55.48 69.2 58.23 68.39C60.97 67.57 63.71 67.1 66.45 67.1C69.2 67.1 71.94 67.57 74.68 68.39C77.42 69.2 80.17 70.35 82.91 71.5',
    streamWidth: 7,
    gap: 3,
  },
  small: {
    wings: 'M50 38.5C38.65 44.83 26.26 44.31 16.7 41.39C6.66 38.32 0.17 30.46 2.18 23.88C4.19 17.31 13.97 14.41 24.01 17.48C33.57 20.41 44.13 26.9 50 38.5ZM50 38.5C55.87 26.9 66.43 20.41 75.99 17.48C86.03 14.41 95.81 17.31 97.82 23.88C99.83 30.46 93.34 38.32 83.3 41.39C73.74 44.31 61.35 44.83 50 38.5Z',
    streams: 'M17.09 48.5C19.83 49.44 22.58 50.38 25.32 51.05C28.06 51.71 30.8 52.1 33.55 52.1C36.29 52.1 39.03 51.71 41.77 51.05C44.52 50.38 47.26 49.44 50 48.5C52.74 47.56 55.48 46.62 58.23 45.95C60.97 45.29 63.71 44.9 66.45 44.9C69.2 44.9 71.94 45.29 74.68 45.95C77.42 46.62 80.17 47.56 82.91 48.5M17.09 71.5C19.83 72.44 22.58 73.38 25.32 74.05C28.06 74.71 30.8 75.1 33.55 75.1C36.29 75.1 39.03 74.71 41.77 74.05C44.52 73.38 47.26 72.44 50 71.5C52.74 70.56 55.48 69.62 58.23 68.95C60.97 68.29 63.71 67.9 66.45 67.9C69.2 67.9 71.94 68.29 74.68 68.95C77.42 69.62 80.17 70.56 82.91 71.5',
    streamWidth: 9.5,
    gap: 4,
  },
}
/** The mark for a dark surface: cream wings, amber cell. */
function markSvg(kind = 'full', wing = '#fff4dc') {
  const d = MARK[kind]
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 6.5 100 100">
<defs>
<mask id="c"><path d="${HEX}" fill="#fff"/><path d="${d.streams}" stroke="#000" stroke-width="${d.streamWidth}" stroke-linecap="square" fill="none"/></mask>
<mask id="w"><rect y="0" width="100" height="110" fill="#fff"/><path d="${HEX}" fill="#000" stroke="#000" stroke-width="${d.gap * 2}" stroke-linejoin="round"/></mask>
<linearGradient id="a" x1="0" y1="0" x2="0" y2="1"><stop offset="0" stop-color="#fbbf24"/><stop offset="1" stop-color="#d97706"/></linearGradient>
</defs>
<path d="${d.wings}" fill="${wing}" mask="url(#w)"/>
<path d="${HEX}" fill="url(#a)" mask="url(#c)"/>
</svg>`
}
const dataUri = (svg) => `data:image/svg+xml;base64,${Buffer.from(svg).toString('base64')}`
const beeSrc = dataUri(markSvg('full'))

/** Favicon: the mark on a dark rounded square, so it shows on light and dark tab bars. */
const FAVICON = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">
<rect width="32" height="32" rx="7" fill="${C.bg}"/>
<svg x="3.5" y="3.5" width="25" height="25" viewBox="0 6.5 100 100">${markSvg('small').replace(/^<svg[^>]*>|<\/svg>$/g, '')}</svg>
</svg>
`

const CARDS = [
  {
    file: 'og/default.png',
    eyebrow: 'Open source',
    title: 'One AI cloud from every GPU you own',
    body: 'rbee stream joins the GPUs in all your machines behind one OpenAI-compatible API.',
  },
  {
    file: 'og/models.png',
    eyebrow: 'Model catalog',
    title: 'Chat, code and image models',
    body: 'Browse HuggingFace and CivitAI, see what fits your GPU, and install it in one click.',
  },
  {
    file: 'og/model-text.png',
    eyebrow: 'Chat and code models',
    title: 'Run this model on your own GPU',
    body: 'rbee stream checks that it fits, downloads the GGUF file to your machine and starts it.',
  },
  {
    file: 'og/model-image.png',
    eyebrow: 'Image models',
    title: 'Generate images on your own GPU',
    body: 'Stable Diffusion checkpoints from CivitAI, running on hardware you control.',
  },
  {
    file: 'og/workers.png',
    eyebrow: 'Workers',
    title: 'Workers for every GPU',
    body: 'The programs that run models on your machines, for CUDA, Metal, ROCm and CPU.',
  },
  {
    file: 'og/connect.png',
    eyebrow: 'Get started',
    title: 'Connect a machine',
    body: 'Install rbee stream on a computer with a GPU and manage it from your browser.',
  },
]

function card({ eyebrow, title, body }) {
  return h(
    'div',
    {
      style: {
        width: '100%',
        height: '100%',
        display: 'flex',
        flexDirection: 'column',
        justifyContent: 'space-between',
        padding: '64px 72px',
        background: C.bg,
        backgroundImage: `radial-gradient(circle at 92% 8%, rgba(245,158,11,0.22), rgba(245,158,11,0) 45%)`,
        color: C.fg,
        fontFamily: 'Geist',
        borderBottom: `10px solid ${C.amber}`,
      },
    },
    h(
      'div',
      { style: { display: 'flex', alignItems: 'center', gap: 18 } },
      h('img', { src: beeSrc, width: 64, height: 64 }),
      h('div', { style: { fontSize: 38, fontWeight: 700, letterSpacing: '-0.02em' } }, 'rbee stream'),
    ),
    h(
      'div',
      { style: { display: 'flex', flexDirection: 'column', gap: 22 } },
      h(
        'div',
        {
          style: {
            fontSize: 26,
            fontWeight: 600,
            color: C.amber,
            textTransform: 'uppercase',
            letterSpacing: '0.08em',
          },
        },
        eyebrow,
      ),
      h(
        'div',
        { style: { fontSize: 76, fontWeight: 700, lineHeight: 1.05, letterSpacing: '-0.035em', maxWidth: 1000 } },
        title,
      ),
      h('div', { style: { fontSize: 32, lineHeight: 1.35, color: C.muted, maxWidth: 960 } }, body),
    ),
    h(
      'div',
      { style: { display: 'flex', justifyContent: 'space-between', fontSize: 28, color: C.muted } },
      h('div', { style: { color: C.fg, fontWeight: 600 } }, 'rbee.stream'),
      h('div', {}, 'Free and open source'),
    ),
  )
}

function icon(size) {
  return h(
    'div',
    {
      style: {
        width: '100%',
        height: '100%',
        display: 'flex',
        alignItems: 'center',
        justifyContent: 'center',
        background: C.bg,
      },
    },
    h('img', { src: beeSrc, width: Math.round(size * 0.78), height: Math.round(size * 0.78) }),
  )
}

async function render(file, element, width, height) {
  const png = Buffer.from(await new ImageResponse(element, { width, height, fonts }).arrayBuffer())
  const out = join(publicDir, file)
  await mkdir(dirname(out), { recursive: true })
  await writeFile(out, png)
  console.log(`${file}  ${width}×${height}  ${(png.length / 1024).toFixed(0)} KiB`)
}

for (const c of CARDS) await render(c.file, card(c), 1200, 630)
await render('apple-touch-icon.png', icon(180), 180, 180)
await render('icon-192.png', icon(192), 192, 192)
await render('icon-512.png', icon(512), 512, 512)
await writeFile(join(publicDir, 'favicon.svg'), FAVICON)
console.log('favicon.svg')

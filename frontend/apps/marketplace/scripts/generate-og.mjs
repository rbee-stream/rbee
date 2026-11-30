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

// Same drawing as BeeMark in @rbee/ui/icons.
const BEE = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 24 24">
<ellipse cx="12" cy="13" rx="5" ry="6" fill="#f59e0b"/>
<rect x="7" y="10" width="10" height="1.5" rx="0.75" fill="#18181b"/>
<rect x="7" y="13" width="10" height="1.5" rx="0.75" fill="#18181b"/>
<rect x="7" y="16" width="10" height="1.5" rx="0.75" fill="#18181b"/>
<rect x="9" y="4.5" width="6" height="5" rx="1.5" fill="#18181b"/>
<ellipse cx="8" cy="11" rx="3" ry="4" fill="#f59e0b" opacity="0.7" transform="rotate(-25 8 11)"/>
<ellipse cx="16" cy="11" rx="3" ry="4" fill="#f59e0b" opacity="0.7" transform="rotate(25 16 11)"/>
<line x1="10.5" y1="5.5" x2="9" y2="3" stroke="#18181b" stroke-width="1" stroke-linecap="round"/>
<line x1="13.5" y1="5.5" x2="15" y2="3" stroke="#18181b" stroke-width="1" stroke-linecap="round"/>
<polygon points="9,2.2 8.5,3.5 9.5,3.5" fill="#18181b"/>
<polygon points="15,2.2 14.5,3.5 15.5,3.5" fill="#18181b"/>
</svg>`
// On the dark brand background the charcoal head and antennae vanish, so draw them light there.
const BEE_ON_DARK = BEE.replace(
  /(<rect x="9"[^>]*fill=")#18181b|(<line[^>]*stroke=")#18181b|(<polygon[^>]*fill=")#18181b/g,
  (_m, a, b, c) => `${a ?? b ?? c}#e2e8f0`,
).replace(/#18181b/g, '#0b1220')
const beeSrc = `data:image/svg+xml;base64,${Buffer.from(BEE_ON_DARK).toString('base64')}`

/** Favicon: the bee on a dark rounded square, so it shows on light and dark tab bars. */
const FAVICON = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 32 32">
<rect width="32" height="32" rx="7" fill="${C.bg}"/>
<g transform="translate(3 3) scale(1.0833)">${BEE_ON_DARK.replace(/^<svg[^>]*>|<\/svg>$/g, '')}</g>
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

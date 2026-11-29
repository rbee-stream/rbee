// rbee.stream home: what rbee is, how to start, and a few models to try.
import { Eye, Image as ImageIcon, MessageSquare, Mic } from 'lucide-react'
import type { Metadata } from 'next'
import Link from 'next/link'
import { MachinesPreview } from '@/components/site/MachinesPreview'
import { FEATURED_MODELS } from '@/lib/catalog'
import { pageMetadata, SITE } from '@/lib/seo'

export const metadata: Metadata = pageMetadata({
  title: { absolute: SITE.homeTitle },
  description: SITE.description,
  path: '/',
})

// Structured data so search engines know the site and the software it is for.
const JSON_LD = [
  {
    '@context': 'https://schema.org',
    '@type': 'WebSite',
    name: SITE.name,
    url: SITE.url,
    description: SITE.description,
  },
  {
    '@context': 'https://schema.org',
    '@type': 'SoftwareApplication',
    name: SITE.name,
    url: SITE.url,
    description: SITE.description,
    applicationCategory: 'DeveloperApplication',
    operatingSystem: 'Linux, macOS',
    license: 'https://www.gnu.org/licenses/gpl-3.0.html',
    offers: { '@type': 'Offer', price: '0', priceCurrency: 'USD' },
  },
]

const STEPS = [
  {
    title: 'Install rbee stream on each machine',
    body: 'One command. It sets up a small background service that knows your GPUs.',
    code: 'curl -fsSL https://rbee.stream/install | sh',
  },
  {
    title: 'Connect it to this site',
    body: 'Your browser talks to the machine directly over your own network. Nothing passes through our servers.',
  },
  {
    title: 'Pick a model, press Install',
    body: 'rbee stream checks that it fits your GPU, downloads it and starts it.',
  },
]

const KINDS = [
  {
    icon: MessageSquare,
    title: 'Chat and code',
    body: 'Llama, Qwen, Mistral and other LLMs in GGUF format.',
    worker: 'llm-worker-rbee',
    available: true,
    href: '/models?type=chat',
  },
  {
    icon: ImageIcon,
    title: 'Images',
    body: 'Stable Diffusion 1.5, SDXL and FLUX, plus CivitAI checkpoints.',
    worker: 'sd-worker-rbee',
    available: true,
    href: '/models?type=image',
  },
  {
    icon: Mic,
    title: 'Speech to text',
    body: 'Whisper models for transcription.',
    worker: 'whisper',
    available: false,
  },
  {
    icon: Eye,
    title: 'Vision',
    body: 'Models that read images and text together.',
    worker: 'multimodal',
    available: false,
  },
]

const PROMISES = [
  { title: 'No relay server', body: 'The page sends jobs to rbee stream on your machine. We never see them.' },
  { title: 'Every GPU, one place', body: 'All your machines show up side by side, whatever GPU they have.' },
  {
    title: 'Fit check before download',
    body: 'rbee stream compares a model to your GPU memory before you download it.',
  },
  { title: 'Open source', body: 'Read the code, run it offline, keep it forever.' },
]

export default function HomePage() {
  return (
    <>
      <script
        type="application/ld+json"
        // biome-ignore lint/security/noDangerouslySetInnerHtml: static JSON we build above, with "<" escaped.
        dangerouslySetInnerHTML={{ __html: JSON.stringify(JSON_LD).replace(/</g, '\\u003c') }}
      />
      <section className="mx-auto flex max-w-7xl flex-wrap items-center gap-14 px-4 pt-20 pb-20 sm:px-8 lg:pt-24">
        <div className="flex min-w-0 flex-[1_1_480px] flex-col gap-7">
          <span className="font-mono text-[13px] uppercase tracking-[0.06em] text-amber-400">
            Open source · runs on hardware you own
          </span>
          <h1 className="text-5xl font-semibold leading-[1.04] tracking-[-0.035em] sm:text-6xl">
            Pick a model.
            <br />
            Run it on your own GPUs.
          </h1>
          <p className="max-w-[34em] text-xl leading-relaxed text-muted-foreground">
            rbee.stream is a model catalog that installs straight onto the machines you already have: the gaming PC, the
            Mac, the old server in the closet. Nothing goes through our servers.
          </p>
          <div className="flex flex-wrap gap-3">
            <Link
              href="/models"
              className="rounded bg-primary px-5 py-3.5 font-semibold text-primary-foreground hover:bg-amber-400"
            >
              Browse models
            </Link>
            <Link
              href="/connect"
              className="rounded border border-input px-5 py-3.5 font-medium hover:border-amber-400"
            >
              Connect a machine
            </Link>
          </div>
          <span className="text-sm text-[#8794a8]">Models from HuggingFace and CivitAI. Linux and macOS.</span>
        </div>
        <MachinesPreview />
      </section>

      <section className="border-t border-border bg-muted">
        <div className="mx-auto flex max-w-7xl flex-col gap-10 px-4 py-20 sm:px-8">
          <h2 className="text-4xl font-semibold tracking-tight">Three steps, then it’s just clicking</h2>
          <ol className="grid grid-cols-[repeat(auto-fit,minmax(280px,1fr))] gap-5">
            {STEPS.map((step, i) => (
              <li key={step.title} className="flex flex-col gap-3.5 rounded-md border border-border bg-card p-7">
                <span className="font-mono text-sm text-amber-400">{String(i + 1).padStart(2, '0')}</span>
                <h3 className="text-xl font-semibold">{step.title}</h3>
                <p className="leading-relaxed text-muted-foreground">{step.body}</p>
                {step.code && (
                  <code className="overflow-x-auto whitespace-nowrap rounded border border-border bg-[#0a111e] px-3.5 py-3 font-mono text-[13px]">
                    {step.code}
                  </code>
                )}
              </li>
            ))}
          </ol>
        </div>
      </section>

      <section className="mx-auto flex max-w-7xl flex-col gap-10 px-4 py-20 sm:px-8">
        <div className="flex flex-wrap items-end justify-between gap-6">
          <div className="flex flex-col gap-2.5">
            <h2 className="text-4xl font-semibold tracking-tight">What you can run</h2>
            <p className="text-[17px] text-muted-foreground">Each kind of model runs on its own rbee stream worker.</p>
          </div>
          <Link href="/models" className="py-3 text-amber-400 hover:text-amber-300">
            See all models →
          </Link>
        </div>
        <div className="grid grid-cols-[repeat(auto-fit,minmax(240px,1fr))] gap-5">
          {KINDS.map((kind) => {
            const body = (
              <>
                <kind.icon
                  aria-hidden="true"
                  className={`size-7 ${kind.available ? 'text-amber-400' : 'text-[#8794a8]'}`}
                />
                <span className="text-lg font-semibold">{kind.title}</span>
                <span className="leading-normal text-muted-foreground">{kind.body}</span>
                <span className={`font-mono text-xs ${kind.available ? 'text-emerald-300' : 'text-[#8794a8]'}`}>
                  {kind.worker} · {kind.available ? 'available' : 'coming soon'}
                </span>
              </>
            )
            return kind.available && kind.href ? (
              <Link
                key={kind.title}
                href={kind.href}
                className="flex flex-col gap-3 rounded-md border border-border bg-card p-6 hover:border-[#496288]"
              >
                {body}
              </Link>
            ) : (
              <div
                key={kind.title}
                className="flex flex-col gap-3 rounded-md border border-dashed border-[#33425c] bg-muted p-6"
              >
                {body}
              </div>
            )
          })}
        </div>
      </section>

      <section className="border-t border-border">
        <div className="mx-auto flex max-w-7xl flex-col gap-8 px-4 py-20 sm:px-8">
          <h2 className="text-4xl font-semibold tracking-tight">Good first models</h2>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(250px,1fr))] gap-4">
            {FEATURED_MODELS.map((m) => (
              <Link
                key={m.id}
                href={m.href}
                className="flex flex-col gap-3 rounded-md border border-border bg-card p-5 hover:border-[#496288]"
              >
                <span className="font-mono text-xs text-[#8794a8]">{m.org}</span>
                <span className="text-lg font-semibold">{m.name}</span>
                <div className="flex flex-wrap gap-1.5 text-xs">
                  <span className="rounded-sm bg-[#1b2433] px-2 py-0.5 text-[#cdd5e1]">{m.kindLabel}</span>
                  <span className="rounded-sm bg-[#1b2433] px-2 py-0.5 text-[#cdd5e1]">{m.format}</span>
                </div>
                <span className="text-sm text-muted-foreground">
                  ≈{m.downloadGb} GB · needs ≈{m.memoryGb} GB
                </span>
              </Link>
            ))}
          </div>
        </div>
      </section>

      <section className="border-t border-border bg-muted">
        <div className="mx-auto flex max-w-7xl flex-wrap gap-14 px-4 py-20 sm:px-8">
          <div className="flex min-w-0 flex-[1_1_380px] flex-col gap-4">
            <h2 className="text-4xl font-semibold tracking-tight">Your machines, your files</h2>
            <p className="text-lg leading-relaxed text-muted-foreground">
              This website is only a remote control. Model files download from HuggingFace straight to your disk, and
              your prompts never leave your network.
            </p>
          </div>
          <div className="grid min-w-0 flex-[1_1_520px] grid-cols-[repeat(auto-fit,minmax(220px,1fr))] gap-7">
            {PROMISES.map((p) => (
              <div key={p.title} className="flex flex-col gap-2">
                <span className="text-[17px] font-semibold">{p.title}</span>
                <span className="leading-normal text-muted-foreground">{p.body}</span>
              </div>
            ))}
          </div>
        </div>
      </section>
    </>
  )
}

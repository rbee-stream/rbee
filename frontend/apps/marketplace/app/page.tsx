// rbee.stream home: what rbee stream does for you, what it runs on, how it works and how to start.
// Leads with what the reader gets; the architecture comes after. The model catalog and machine
// dashboard are extras this website offers on top. Artwork: public/home (see components/site/Photo).
import type { Metadata } from 'next'
import Link from 'next/link'
import { Photo } from '@/components/site/Photo'
import { TrackInstallCopy } from '@/components/site/TrackInstallCopy'
import { urls } from '@/lib/env'
import { pageMetadata, SITE } from '@/lib/seo'

export const metadata: Metadata = pageMetadata({
  title: { absolute: SITE.homeTitle },
  description: SITE.description,
  path: '/',
})

const INSTALL_DOCS = `${urls.docs}/getting-started/installation`
const INSTALL_CMD = 'curl -fsSL https://rbee.stream/install | sh'

// Structured data so search engines know the software this site is for.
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
    // SoftwareSourceCode, not SoftwareApplication: Google's SoftwareApplication rich result
    // requires ratings or reviews, and fails validation without them.
    '@type': 'SoftwareSourceCode',
    name: SITE.name,
    url: SITE.url,
    description: SITE.description,
    codeRepository: urls.github.repo,
    programmingLanguage: 'Rust',
    runtimePlatform: 'Linux, macOS',
    license: 'https://www.gnu.org/licenses/gpl-3.0.html',
  },
]

// What changes for the reader. Each card is built around its picture.
const OUTCOMES = [
  {
    image: 'idle-gpu',
    title: 'Stop paying by the token',
    body: 'You already paid for the hardware. Run long agent sessions, batch jobs and experiments as often as you like. The only running cost is power.',
  },
  {
    image: 'home',
    title: 'Keep your code and data at home',
    body: 'Prompts, files and answers stay on machines you own. Nothing is sent to a cloud provider, and it keeps working when the internet doesn’t.',
  },
  {
    image: 'one-address',
    title: 'Set it up once, use it everywhere',
    body: 'One address for every model on every machine. Point your tools at it once; rbee stream sends each request to a machine that has the model.',
  },
]

// Labels pinned onto the hardware photo, at the position of each item (percent of the image).
const HARDWARE_PINS = [
  { label: 'NVIDIA · CUDA', x: 29, y: 15 },
  { label: 'Mac · Apple Silicon', x: 64, y: 8 },
  { label: 'Mini PC · CPU', x: 54, y: 41 },
  { label: 'Old server', x: 22, y: 64 },
  { label: 'AMD · ROCm', x: 72, y: 58 },
]

const HARDWARE_POINTS = [
  'No matching cards and no new server. NVIDIA, AMD, Apple Silicon and plain CPUs work side by side.',
  'Big models go to the big GPU, small ones to the laptop. You choose where each model runs.',
  'Each model runs in its own process, so stopping one never takes down the others.',
  'Works over your home network or Tailscale. No Kubernetes, no cluster to look after.',
]

const RUNS = [
  { title: 'Chat and code models', body: 'Llama, Qwen, Mistral, Gemma, Phi and DeepSeek, in GGUF format.' },
  { title: 'Image generation', body: 'Stable Diffusion checkpoints, including the ones on CivitAI.' },
  { title: 'Speech and vision', body: 'Next on the roadmap.', soon: true },
]

const PARTS = [
  {
    name: 'rbee',
    role: 'What you type',
    body: 'The command line. Download models, start them and send prompts from any machine.',
  },
  {
    name: 'queen-rbee',
    role: 'Decides where it runs',
    body: 'One per network. Serves the OpenAI-compatible API on port 7833 and picks a machine for each request. Needs no GPU.',
  },
  {
    name: 'rbee-hive',
    role: 'Looks after one machine',
    body: 'Finds the GPUs, downloads models to that machine, and starts and stops its workers.',
  },
  {
    name: 'Workers',
    role: 'Do the work',
    body: 'One model on one GPU each. Separate processes, so one stopping affects nothing else.',
  },
]

const FIT = [
  {
    title: 'You have one computer',
    body: 'Ollama or LM Studio is simpler, and excellent. rbee stream is for when you have more than one machine and want them to work together.',
  },
  {
    title: 'You use cloud AI APIs',
    body: 'They’re convenient, but you pay per token and send them your data. With rbee stream the hardware is yours, and so is the model version.',
  },
  {
    title: 'You run a data center',
    body: 'Kubernetes stacks are built for that. rbee stream is built for a home lab or an office: a few machines, plain programs, no cluster.',
  },
]

const STEPS = [
  {
    title: 'Install rbee stream on each machine',
    body: 'One line. Installs rbee, queen-rbee and rbee-hive into ~/.local/bin. Linux and macOS, Intel/AMD and ARM.',
    code: INSTALL_CMD,
  },
  {
    title: 'Start a hive on each GPU machine, and the queen',
    body: 'On a single machine they run side by side. Across machines, the hive needs a token, and the queen a key for your tools.',
    code: '# on the GPU machine\nRBEE_BIND_ADDR=0.0.0.0 RBEE_TOKEN=$TOKEN rbee-hive\n\n# on the queen machine\nRBEE_HIVES=gpu=http://gpu-box:7835 RBEE_TOKEN=$TOKEN \\\n  RBEE_BIND_ADDR=0.0.0.0 RBEE_API_KEY=$KEY queen-rbee',
  },
  {
    title: 'Download a model and start it',
    body: 'From the command line, or with one click from the model catalog on this site.',
    code: 'rbee model --hive gpu download Qwen/Qwen2.5-7B-Instruct-GGUF\nrbee worker --hive gpu spawn --model Qwen/Qwen2.5-7B-Instruct-GGUF --worker cuda',
  },
  {
    title: 'Point your tools at the queen',
    body: 'Anything that accepts an OpenAI base URL works: editors, coding agents, chat apps, scripts.',
    code: 'export OPENAI_BASE_URL=http://queen-box:7833/v1\nexport OPENAI_API_KEY=$KEY',
  },
]

const EXTRAS = [
  {
    title: 'Find a model that fits',
    body: 'Browse chat, code and image models from HuggingFace and CivitAI, see which ones fit your GPUs, and send one to a machine.',
    href: '/models',
    cta: 'Browse models',
  },
  {
    title: 'See your machines live',
    body: 'Pair a machine with your browser to see its GPUs, models and workers. The page talks to your machine directly.',
    href: '/connect',
    cta: 'Connect a machine',
  },
  {
    title: 'Pick the right worker',
    body: 'The workers rbee stream can install, for each kind of model and GPU.',
    href: '/workers',
    cta: 'See workers',
  },
]

function Code({ children }: { children: string }) {
  return (
    <pre className="overflow-x-auto rounded border border-border bg-[#0a111e] px-3.5 py-3 font-mono text-[13px] leading-relaxed">
      <code>{children}</code>
    </pre>
  )
}

function Eyebrow({ children }: { children: React.ReactNode }) {
  return <span className="font-mono text-[13px] uppercase tracking-[0.08em] text-amber-400">{children}</span>
}

function SectionHead({ eyebrow, title, children }: { eyebrow: string; title: string; children?: React.ReactNode }) {
  return (
    <div className="flex max-w-[44em] flex-col gap-3">
      <Eyebrow>{eyebrow}</Eyebrow>
      <h2 className="text-balance text-4xl font-semibold tracking-tight sm:text-[2.75rem] sm:leading-[1.1]">{title}</h2>
      {children ? <p className="text-lg leading-relaxed text-muted-foreground">{children}</p> : null}
    </div>
  )
}

export default function HomePage() {
  return (
    <>
      <script
        type="application/ld+json"
        // biome-ignore lint/security/noDangerouslySetInnerHtml: static JSON we build above, with "<" escaped.
        dangerouslySetInnerHTML={{ __html: JSON.stringify(JSON_LD).replace(/</g, '\\u003c') }}
      />

      {/* Hero: the photo fills the section; its dark left side carries the text. */}
      <section className="relative isolate overflow-hidden border-b border-border">
        <Photo
          name="hero"
          widths={[960, 1536]}
          width={1536}
          height={1024}
          sizes="100vw"
          priority
          className="absolute inset-0 -z-20 h-full w-full object-cover object-[72%_center]"
        />
        <div
          aria-hidden="true"
          className="absolute inset-0 -z-10 bg-gradient-to-r from-background via-background/85 to-background/10 max-lg:via-background/90 max-lg:to-background/60"
        />
        <div aria-hidden="true" className="absolute inset-x-0 bottom-0 -z-10 h-40 bg-gradient-to-t from-background" />

        <div className="mx-auto flex min-h-[640px] max-w-7xl flex-col justify-center gap-8 px-4 py-24 sm:px-8 lg:min-h-[720px]">
          <Eyebrow>Free · open source · runs on your own hardware</Eyebrow>
          <h1 className="max-w-[12em] text-balance text-5xl font-semibold leading-[1.02] tracking-[-0.035em] sm:text-7xl">
            Put every GPU you own to work.
          </h1>
          <p className="max-w-[32em] text-xl leading-relaxed text-[#c9d2df]">
            Your gaming PC, your Mac and the server in the closet sit idle most of the day. rbee stream joins them into
            one private AI for your editor, your agents and your scripts. No per-token bills. Nothing leaves your
            network.
          </p>
          <div className="flex flex-wrap gap-3">
            <a
              href="#get-started"
              className="rounded bg-primary px-6 py-3.5 font-semibold text-primary-foreground hover:bg-amber-400"
            >
              Get started free
            </a>
            <a
              href="#how-it-works"
              className="rounded border border-input bg-background/40 px-6 py-3.5 font-medium backdrop-blur hover:border-amber-400"
            >
              See how it works
            </a>
          </div>
          <ul className="flex flex-wrap gap-x-5 gap-y-2 text-sm text-[#8794a8]">
            <li>Linux and macOS</li>
            <li>NVIDIA, AMD, Apple Silicon and CPU</li>
            <li>Works with any OpenAI-compatible tool</li>
            <li>Early release (0.1)</li>
          </ul>
        </div>
      </section>

      {/* Outcomes: what changes for the reader, one picture each. */}
      <section className="mx-auto flex max-w-7xl flex-col gap-12 px-4 py-24 sm:px-8">
        <SectionHead eyebrow="What you get" title="Your own AI, on machines you already have">
          The models are free and the computers are already on your desk. rbee stream is what makes them one service.
        </SectionHead>
        <div className="grid gap-6 md:grid-cols-3">
          {OUTCOMES.map((o) => (
            <article
              key={o.title}
              className="group flex flex-col overflow-hidden rounded-lg border border-border bg-card"
            >
              <div className="relative aspect-[4/3] overflow-hidden">
                <Photo
                  name={o.image}
                  widths={[640]}
                  width={640}
                  height={640}
                  sizes="(min-width: 768px) 33vw, 100vw"
                  className="h-full w-full object-cover transition-transform duration-700 group-hover:scale-[1.03]"
                />
                <div aria-hidden="true" className="absolute inset-x-0 bottom-0 h-1/2 bg-gradient-to-t from-card" />
              </div>
              <div className="-mt-6 flex flex-col gap-2.5 px-6 pb-7">
                <h3 className="relative text-xl font-semibold">{o.title}</h3>
                <p className="leading-relaxed text-muted-foreground">{o.body}</p>
              </div>
            </article>
          ))}
        </div>
      </section>

      {/* Hardware: the photo of mismatched machines, labelled, with the points beside it. */}
      <section className="border-t border-border bg-muted">
        <div className="mx-auto grid max-w-7xl grid-cols-1 items-center gap-12 px-4 py-24 sm:px-8 lg:grid-cols-[1.25fr_1fr]">
          <figure className="relative overflow-hidden rounded-lg border border-border">
            <Photo
              name="hardware"
              widths={[800, 1440]}
              width={1440}
              height={840}
              sizes="(min-width: 1024px) 55vw, 100vw"
              className="h-auto w-full"
            />
            <div aria-hidden="true" data-md="skip">
              {HARDWARE_PINS.map((pin) => (
                <span
                  key={pin.label}
                  style={{ left: `${pin.x}%`, top: `${pin.y}%` }}
                  className="absolute -translate-x-1/2 whitespace-nowrap rounded-full border border-amber-400/40 bg-background/80 px-2.5 py-1 font-mono text-[11px] text-amber-300 backdrop-blur max-sm:hidden"
                >
                  {pin.label}
                </span>
              ))}
            </div>
          </figure>
          <div className="flex flex-col gap-8">
            <SectionHead eyebrow="Use what you have" title="Every machine pulls its weight">
              Whatever is in the house joins in. Add a machine and its GPUs become part of your AI.
            </SectionHead>
            <ul className="flex flex-col gap-4">
              {HARDWARE_POINTS.map((point) => (
                <li key={point} className="flex gap-3 leading-relaxed text-muted-foreground">
                  <span aria-hidden="true" className="mt-2.5 size-1.5 shrink-0 rotate-45 bg-amber-400" />
                  {point}
                </li>
              ))}
            </ul>
          </div>
        </div>
      </section>

      {/* Tools: nothing changes for the reader's tools but one line. */}
      <section className="mx-auto grid max-w-7xl grid-cols-1 items-center gap-12 px-4 py-24 sm:px-8 lg:grid-cols-[1fr_1.1fr]">
        <div className="flex flex-col gap-8">
          <SectionHead eyebrow="Keep your tools" title="Change one line, keep everything else">
            Your editor, coding agent, chat app and scripts already speak the OpenAI API. Give them the queen’s address
            instead, and they run on your machines.
          </SectionHead>
          <div className="grid gap-3 sm:grid-cols-3 lg:grid-cols-1">
            {RUNS.map((r) => (
              <div key={r.title} className="flex flex-col gap-1.5 rounded-md border border-border bg-card p-4">
                <h3 className="flex items-center gap-2 font-semibold">
                  {r.title}
                  {r.soon ? (
                    <span className="rounded-full border border-border px-2 py-0.5 text-[11px] font-normal text-[#8794a8]">
                      soon
                    </span>
                  ) : null}
                </h3>
                <p className="text-sm leading-relaxed text-muted-foreground">{r.body}</p>
              </div>
            ))}
          </div>
        </div>

        <div className="flex min-w-0 flex-col overflow-hidden rounded-lg border border-border bg-card shadow-[0_30px_80px_-30px_rgba(245,158,11,0.25)]">
          <div data-md="skip" className="flex items-center justify-between border-b border-border px-4 py-2.5 text-sm">
            <span className="flex items-center gap-2">
              <span className="size-2.5 rounded-full bg-[#22304a]" />
              <span className="size-2.5 rounded-full bg-[#22304a]" />
              <span className="size-2.5 rounded-full bg-[#22304a]" />
              <span className="ml-2 font-medium">Any OpenAI client works</span>
            </span>
            <span className="font-mono text-xs text-[#8794a8]">python</span>
          </div>
          <pre className="overflow-x-auto px-4 py-4 font-mono text-[13px] leading-relaxed">
            <code>
              <span className="text-[#8794a8]">from</span> openai <span className="text-[#8794a8]">import</span> OpenAI
              {'\n\n'}
              {'client = OpenAI(\n'}
              <span className="rounded-sm bg-amber-400/10 outline outline-1 outline-amber-400/30">
                {'    base_url='}
                <span className="text-amber-300">"http://queen-box:7833/v1"</span>
                {','}
              </span>
              {'\n    api_key='}
              <span className="text-amber-300">"your-rbee-token"</span>
              {',\n)\n\n'}
              {'reply = client.chat.completions.create(\n'}
              {'    model='}
              <span className="text-amber-300">"Qwen/Qwen2.5-7B-Instruct-GGUF"</span>
              {',\n    messages=[{'}
              <span className="text-amber-300">"role"</span>
              {': '}
              <span className="text-amber-300">"user"</span>
              {', '}
              <span className="text-amber-300">"content"</span>
              {': '}
              <span className="text-amber-300">"Hello"</span>
              {'}],\n    stream=True,\n)'}
            </code>
          </pre>
          <div className="border-t border-border bg-[#0a111e] px-4 py-3 font-mono text-[13px] text-muted-foreground">
            <span className="text-[#8794a8]">or </span>$ rbee infer --model Qwen/Qwen2.5-7B-Instruct-GGUF "Hello"
          </div>
        </div>
      </section>

      {/* How it works: full-screen honeycomb, with the explanation laid over its dark left side. */}
      <section id="how-it-works" className="relative isolate scroll-mt-4 overflow-hidden border-t border-border">
        <Photo
          name="comb"
          widths={[960, 1792]}
          width={1792}
          height={1024}
          sizes="100vw"
          className="absolute inset-0 -z-20 h-full w-full object-cover object-right"
        />
        <div
          aria-hidden="true"
          className="absolute inset-0 -z-10 bg-gradient-to-r from-background via-background/80 to-background/10 max-lg:via-background/90 max-lg:to-background/70"
        />
        <div className="mx-auto flex min-h-screen max-w-7xl flex-col justify-center px-4 py-24 sm:px-8">
          <div className="flex max-w-3xl flex-col gap-10">
            <SectionHead eyebrow="How it works" title="One queen decides. Every machine does its part.">
              You don’t have to think about which machine runs what. Like a bee colony: a queen sends out the work, a
              hive on each machine manages it, and workers do it. The queen can share a machine with a hive, or run on a
              small always-on box while the GPUs sit elsewhere.
            </SectionHead>
            <ol className="grid gap-4 sm:grid-cols-2">
              {PARTS.map((part, i) => (
                <li
                  key={part.name}
                  className="flex flex-col gap-2 rounded-md border border-border bg-background/70 p-5 backdrop-blur-md"
                >
                  <div className="flex items-baseline justify-between gap-3">
                    <h3 className="font-mono text-lg font-semibold">{part.name}</h3>
                    <span data-md="skip" className="font-mono text-sm text-amber-400">
                      {String(i + 1).padStart(2, '0')}
                    </span>
                  </div>
                  <span className="text-sm text-amber-300/90">{part.role}</span>
                  <p className="text-[15px] leading-relaxed text-muted-foreground">{part.body}</p>
                </li>
              ))}
            </ol>
            <div className="backdrop-blur-md">
              <Code>{`your editor / script / agent
        │  OpenAI API
        ▼
   queen-rbee :7833 ──┬── rbee-hive (gaming-pc, RTX 4090) ── workers
                      ├── rbee-hive (mac-studio, M2 Ultra) ── workers
                      └── rbee-hive (old-server, 2× RTX 3090) ── workers`}</Code>
            </div>
          </div>
        </div>
      </section>

      {/* Fit: honest about when something else is the better choice. */}
      <section className="mx-auto flex max-w-7xl flex-col gap-10 px-4 py-24 sm:px-8">
        <SectionHead eyebrow="Is it for you?" title="Built for more than one machine">
          rbee stream earns its place once you have two or more computers with GPUs. Here’s when something else fits
          better.
        </SectionHead>
        <div className="grid gap-5 md:grid-cols-3">
          {FIT.map((c) => (
            <div key={c.title} className="flex flex-col gap-2.5 border-l-2 border-amber-400/60 py-1 pl-5">
              <h3 className="text-lg font-semibold">{c.title}</h3>
              <p className="leading-relaxed text-muted-foreground">{c.body}</p>
            </div>
          ))}
        </div>
      </section>

      <section id="get-started" className="scroll-mt-4 border-t border-border bg-muted">
        <div className="mx-auto flex max-w-7xl flex-col gap-10 px-4 py-24 sm:px-8">
          <div className="flex flex-wrap items-end justify-between gap-6">
            <SectionHead eyebrow="Get started" title="Running in four steps">
              rbee stream is young: version 0.1. Read the security notes before opening it up beyond your own network.
            </SectionHead>
            <a href={INSTALL_DOCS} className="py-3 text-amber-400 hover:text-amber-300">
              Full installation guide →
            </a>
          </div>
          <ol className="flex flex-col gap-5">
            {STEPS.map((step, i) => (
              <li
                key={step.title}
                className="flex flex-wrap items-start gap-x-10 gap-y-4 rounded-lg border border-border bg-card p-7"
              >
                <div className="flex min-w-0 flex-[1_1_300px] gap-5">
                  <span
                    data-md="skip"
                    className="flex size-10 shrink-0 items-center justify-center rounded-full border border-amber-400/50 font-mono text-sm text-amber-400"
                  >
                    {i + 1}
                  </span>
                  <div className="flex flex-col gap-2">
                    <h3 className="text-xl font-semibold">{step.title}</h3>
                    <p className="leading-relaxed text-muted-foreground">{step.body}</p>
                  </div>
                </div>
                <div className="min-w-0 flex-[2_1_480px]">
                  <TrackInstallCopy>
                    <Code>{step.code}</Code>
                  </TrackInstallCopy>
                </div>
              </li>
            ))}
          </ol>
        </div>
      </section>

      <section className="border-t border-border">
        <div className="mx-auto flex max-w-7xl flex-col gap-10 px-4 py-24 sm:px-8">
          <SectionHead eyebrow="On this website" title="Manage it from your browser">
            Once a machine runs rbee stream, this site can manage it. Nothing goes through our servers: the page talks
            to your machines directly.
          </SectionHead>
          <div className="grid gap-5 md:grid-cols-3">
            {EXTRAS.map((x) => (
              <Link
                key={x.title}
                href={x.href}
                className="flex flex-col gap-3 rounded-lg border border-border bg-card p-6 transition-colors hover:border-amber-400/60"
              >
                <h3 className="text-lg font-semibold">{x.title}</h3>
                <p className="flex-1 leading-relaxed text-muted-foreground">{x.body}</p>
                <span data-md="skip" className="text-amber-400">
                  {x.cta} →
                </span>
              </Link>
            ))}
          </div>
        </div>
      </section>

      {/* Closing call to action over the honeycomb. */}
      <section className="relative isolate overflow-hidden border-t border-border">
        <Photo
          name="honeycomb"
          widths={[900, 1792]}
          width={1792}
          height={768}
          sizes="100vw"
          className="absolute inset-0 -z-20 h-full w-full object-cover object-right"
        />
        <div
          aria-hidden="true"
          className="absolute inset-0 -z-10 bg-gradient-to-r from-background via-background/70 to-transparent"
        />
        <div className="mx-auto flex max-w-7xl flex-col gap-7 px-4 py-28 sm:px-8">
          <h2 className="max-w-[14em] text-balance text-4xl font-semibold tracking-tight sm:text-5xl">
            Your GPUs are idle right now. Give them something to do.
          </h2>
          <p className="max-w-[32em] text-lg leading-relaxed text-[#c9d2df]">
            Install takes one line. Free and open source under GPL-3.0, with no account and no usage fees.
          </p>
          <div className="max-w-xl">
            <TrackInstallCopy>
              <Code>{INSTALL_CMD}</Code>
            </TrackInstallCopy>
          </div>
          <div className="flex flex-wrap gap-3">
            <a
              href={INSTALL_DOCS}
              className="rounded bg-primary px-6 py-3.5 font-semibold text-primary-foreground hover:bg-amber-400"
            >
              Read the install guide
            </a>
            <a
              href={urls.github.repo}
              className="rounded border border-input bg-background/40 px-6 py-3.5 font-medium backdrop-blur hover:border-amber-400"
            >
              View on GitHub
            </a>
          </div>
        </div>
      </section>
    </>
  )
}

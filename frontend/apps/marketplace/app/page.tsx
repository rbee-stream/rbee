// rbee.stream home: what the rbee stream software is, how it works and how to start.
// The model catalog and machine dashboard are extras this website offers on top.
import type { Metadata } from 'next'
import Link from 'next/link'
import { TrackInstallCopy } from '@/components/site/TrackInstallCopy'
import { urls } from '@/lib/env'
import { pageMetadata, SITE } from '@/lib/seo'

export const metadata: Metadata = pageMetadata({
  title: { absolute: SITE.homeTitle },
  description: SITE.description,
  path: '/',
})

const INSTALL_DOCS = `${urls.docs}/getting-started/installation`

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

const PARTS = [
  {
    name: 'rbee',
    role: 'The command line',
    body: 'Start the queen, download models, start workers and send prompts, from any machine.',
  },
  {
    name: 'queen-rbee',
    role: 'The scheduler',
    body: 'One per network. Sends each request to a worker that has the model, and serves the OpenAI-compatible API on port 7833. Needs no GPU.',
  },
  {
    name: 'rbee-hive',
    role: 'One per GPU machine',
    body: 'Detects the GPUs, downloads models to that machine, and starts and stops its workers.',
  },
  {
    name: 'Workers',
    role: 'One model each',
    body: 'Separate processes that run a single model on a single GPU. Stop one and nothing else is affected.',
  },
]

const FEATURES = [
  {
    title: 'Every machine behind one endpoint',
    body: 'The gaming PC, the Mac and the old server answer at the same address. Your tools don’t need to know which machine runs which model.',
  },
  {
    title: 'Mixed hardware',
    body: 'Workers for NVIDIA (CUDA), AMD (ROCm), Apple Silicon (Metal) and plain CPUs run side by side in one system.',
  },
  {
    title: 'No Kubernetes',
    body: 'Three small programs written in Rust. Run them by hand, or at boot with the included systemd units. Works over your LAN or Tailscale.',
  },
  {
    title: 'Stays on your network',
    body: 'Prompts, outputs and model files never leave your machines. Everything listens on localhost unless you open it up, with a shared token.',
  },
  {
    title: 'Chat, code and images',
    body: 'LLM workers for chat and code models in GGUF format, and an image worker for Stable Diffusion. Speech and vision are next.',
  },
  {
    title: 'Free and open source',
    body: 'GPL-3.0. No account and no usage fees. Read the code, change it, run it offline.',
  },
]

const COMPARE = [
  {
    title: 'Ollama, LM Studio',
    body: 'Excellent on one computer. rbee stream is for when you have more than one and want them to work together.',
  },
  {
    title: 'Cloud APIs',
    body: 'Convenient, but you pay per token and send them your data. With rbee stream the hardware is yours and so is the model version.',
  },
  {
    title: 'Kubernetes stacks',
    body: 'Built for data centers. rbee stream is built for a home lab or an office: a few machines, plain daemons, no cluster.',
  },
]

const STEPS = [
  {
    title: 'Install rbee stream on each machine',
    body: 'Installs rbee, queen-rbee and rbee-hive into ~/.local/bin. Linux and macOS, Intel/AMD and ARM.',
    code: 'curl -fsSL https://rbee.stream/install | sh',
  },
  {
    title: 'Start a hive on each GPU machine, and the queen',
    body: 'On a single machine they run side by side. Across machines, give every part the same token.',
    code: '# on the GPU machine\nRBEE_BIND_ADDR=0.0.0.0 RBEE_TOKEN=$TOKEN rbee-hive\n\n# on the queen machine\nRBEE_HIVES=gpu=http://gpu-box:7835 RBEE_TOKEN=$TOKEN queen-rbee',
  },
  {
    title: 'Download a model and start a worker',
    body: 'From the command line, or with one click from the model catalog on this site.',
    code: 'rbee model --hive gpu download Qwen/Qwen2.5-7B-Instruct-GGUF\nrbee hive-jobs --hive gpu worker-spawn --model Qwen/Qwen2.5-7B-Instruct-GGUF --worker cuda',
  },
  {
    title: 'Point your tools at the queen',
    body: 'Anything that accepts an OpenAI base URL works: editors, agents, scripts.',
    code: 'export OPENAI_BASE_URL=http://queen-box:7833/v1',
  },
]

const EXTRAS = [
  {
    title: 'Model catalog',
    body: 'Browse chat, code and image models from HuggingFace and CivitAI, see which ones fit your GPUs, and send one to a machine.',
    href: '/models',
    cta: 'Browse models',
  },
  {
    title: 'Machine dashboard',
    body: 'Pair a hive with your browser to see its GPUs, models and workers live. The page talks to your machine directly.',
    href: '/connect',
    cta: 'Connect a machine',
  },
  {
    title: 'Worker catalog',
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
            Open source · GPL-3.0 · written in Rust
          </span>
          <h1 className="text-5xl font-semibold leading-[1.04] tracking-[-0.035em] sm:text-6xl">
            One AI cloud from every GPU you own.
          </h1>
          <p className="max-w-[34em] text-xl leading-relaxed text-muted-foreground">
            rbee stream joins the GPUs in your desktops, laptops and servers into one system. Run models on any of them,
            and reach them all through a single OpenAI-compatible API.
          </p>
          <div className="flex flex-wrap gap-3">
            <a
              href={INSTALL_DOCS}
              className="rounded bg-primary px-5 py-3.5 font-semibold text-primary-foreground hover:bg-amber-400"
            >
              Get started
            </a>
            <a
              href={urls.github.repo}
              className="rounded border border-input px-5 py-3.5 font-medium hover:border-amber-400"
            >
              View on GitHub
            </a>
          </div>
          <span className="text-sm text-[#8794a8]">
            Linux and macOS · NVIDIA, AMD, Apple Silicon and CPU · Early release
          </span>
        </div>

        <div className="flex min-w-0 flex-[1_1_440px] flex-col overflow-hidden rounded-md border border-border bg-card">
          <div data-md="skip" className="flex items-center justify-between border-b border-border px-4 py-2.5 text-sm">
            <span className="font-medium">Any OpenAI client works</span>
            <span className="font-mono text-xs text-[#8794a8]">python</span>
          </div>
          <pre className="overflow-x-auto px-4 py-4 font-mono text-[13px] leading-relaxed">
            <code>
              <span className="text-[#8794a8]">from</span> openai <span className="text-[#8794a8]">import</span> OpenAI
              {'\n\n'}
              {'client = OpenAI(\n'}
              {'    base_url='}
              <span className="text-amber-300">"http://queen-box:7833/v1"</span>
              {',\n    api_key='}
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

      <section id="how-it-works" className="scroll-mt-4 border-t border-border bg-muted">
        <div className="mx-auto flex max-w-7xl flex-col gap-10 px-4 py-20 sm:px-8">
          <div className="flex max-w-[44em] flex-col gap-3">
            <h2 className="text-4xl font-semibold tracking-tight">How it works</h2>
            <p className="text-lg leading-relaxed text-muted-foreground">
              Like a bee colony: one queen decides, a hive on each machine manages, and workers do the work. The queen
              can share a machine with a hive, or run on a small always-on box while the GPUs sit elsewhere.
            </p>
          </div>
          <ol className="grid grid-cols-[repeat(auto-fit,minmax(240px,1fr))] gap-5">
            {PARTS.map((part, i) => (
              <li key={part.name} className="flex flex-col gap-3 rounded-md border border-border bg-card p-6">
                <span data-md="skip" className="font-mono text-sm text-amber-400">
                  {String(i + 1).padStart(2, '0')}
                </span>
                <div className="flex flex-col gap-1">
                  <h3 className="font-mono text-lg font-semibold">{part.name}</h3>
                  <span className="text-sm text-[#8794a8]">{part.role}</span>
                </div>
                <p className="leading-relaxed text-muted-foreground">{part.body}</p>
              </li>
            ))}
          </ol>
          <Code>{`your editor / script / agent
        │  OpenAI API
        ▼
   queen-rbee :7833 ──┬── rbee-hive (gaming-pc, RTX 4090) ── workers
                      ├── rbee-hive (mac-studio, M2 Ultra) ── workers
                      └── rbee-hive (old-server, 2× RTX 3090) ── workers`}</Code>
        </div>
      </section>

      <section className="mx-auto flex max-w-7xl flex-col gap-10 px-4 py-20 sm:px-8">
        <h2 className="text-4xl font-semibold tracking-tight">Why rbee stream</h2>
        <div className="grid grid-cols-[repeat(auto-fit,minmax(300px,1fr))] gap-x-10 gap-y-9">
          {FEATURES.map((f) => (
            <div key={f.title} className="flex flex-col gap-2">
              <h3 className="text-lg font-semibold">{f.title}</h3>
              <p className="leading-relaxed text-muted-foreground">{f.body}</p>
            </div>
          ))}
        </div>
      </section>

      <section className="border-t border-border">
        <div className="mx-auto flex max-w-7xl flex-col gap-8 px-4 py-20 sm:px-8">
          <h2 className="text-4xl font-semibold tracking-tight">Compared with</h2>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(280px,1fr))] gap-5">
            {COMPARE.map((c) => (
              <div key={c.title} className="flex flex-col gap-2.5 rounded-md border border-border bg-card p-6">
                <h3 className="text-lg font-semibold">{c.title}</h3>
                <p className="leading-relaxed text-muted-foreground">{c.body}</p>
              </div>
            ))}
          </div>
        </div>
      </section>

      <section id="get-started" className="scroll-mt-4 border-t border-border bg-muted">
        <div className="mx-auto flex max-w-7xl flex-col gap-10 px-4 py-20 sm:px-8">
          <div className="flex flex-wrap items-end justify-between gap-6">
            <div className="flex flex-col gap-2.5">
              <h2 className="text-4xl font-semibold tracking-tight">Get started</h2>
              <p className="text-[17px] text-muted-foreground">
                rbee stream is young: version 0.1. Read the security notes before opening it up beyond your own network.
              </p>
            </div>
            <a href={INSTALL_DOCS} className="py-3 text-amber-400 hover:text-amber-300">
              Full installation guide →
            </a>
          </div>
          <ol className="flex flex-col gap-5">
            {STEPS.map((step, i) => (
              <li
                key={step.title}
                className="flex flex-wrap items-start gap-x-10 gap-y-4 rounded-md border border-border bg-card p-7"
              >
                <div className="flex min-w-0 flex-[1_1_300px] flex-col gap-3">
                  <span data-md="skip" className="font-mono text-sm text-amber-400">
                    {String(i + 1).padStart(2, '0')}
                  </span>
                  <h3 className="text-xl font-semibold">{step.title}</h3>
                  <p className="leading-relaxed text-muted-foreground">{step.body}</p>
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
        <div className="mx-auto flex max-w-7xl flex-col gap-10 px-4 py-20 sm:px-8">
          <div className="flex max-w-[44em] flex-col gap-3">
            <h2 className="text-4xl font-semibold tracking-tight">Extras on this website</h2>
            <p className="text-lg leading-relaxed text-muted-foreground">
              Once a machine runs rbee stream, this site can manage it from your browser. Nothing goes through our
              servers: the page talks to your machines directly.
            </p>
          </div>
          <div className="grid grid-cols-[repeat(auto-fit,minmax(280px,1fr))] gap-5">
            {EXTRAS.map((x) => (
              <Link
                key={x.title}
                href={x.href}
                className="flex flex-col gap-3 rounded-md border border-border bg-card p-6 hover:border-[#496288]"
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
    </>
  )
}

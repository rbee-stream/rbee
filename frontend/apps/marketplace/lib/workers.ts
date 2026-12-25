// The workers that a hive can install, with the platforms they are released for.
import { RELEASED_BUILDS } from '@rbee/client'
import type { HFFilterWorker } from '@rbee/ui/marketplace/organisms/HFFilterSidebar'

type Backend = (typeof RELEASED_BUILDS)[number]['backend']

export interface WorkerBuild {
  backend: Backend
  label: string
  /** "Linux x86_64, macOS x86_64" */
  platforms: string
  /** What the device needs, if that is more than its platform */
  needs?: string
  install: string
}

export interface SiteWorker extends HFFilterWorker {
  license: string
  image: string
  source: string
  formats: string[]
  builds: WorkerBuild[]
}

const BACKEND_LABELS: Record<Backend, string> = { cpu: 'CPU', cuda: 'CUDA', metal: 'Metal' }
const OS_LABELS = { linux: 'Linux', macos: 'macOS' }

function buildsOf(kind: (typeof RELEASED_BUILDS)[number]['kind']): WorkerBuild[] {
  const released = RELEASED_BUILDS.filter((build) => build.kind === kind)
  return [...new Set(released.map((build) => build.backend))].map((backend) => {
    const builds = released.filter((build) => build.backend === backend)
    const compute = builds.find((build) => build.min_compute)?.min_compute
    return {
      backend,
      label: BACKEND_LABELS[backend],
      platforms: builds.map((build) => `${OS_LABELS[build.os]} ${build.arch}`).join(', '),
      ...(compute && { needs: `NVIDIA GPU with compute capability ${compute.join('.')} or higher` }),
      install: `rbee worker install ${backend}`,
    }
  })
}

const builds = buildsOf('llm')

export const WORKERS: SiteWorker[] = [
  {
    id: 'llm-worker-rbee',
    name: 'LLM Worker rbee',
    description: `Candle-based LLM inference worker for text generation and chat. Runs on ${new Intl.ListFormat('en').format(builds.map((build) => build.label))}.`,
    license: 'GPL-3.0-or-later',
    image: '/images/llm-worker-rbee.webp',
    source: 'https://github.com/rbee-stream/rbee/tree/development/bin/30_llm_worker_rbee',
    formats: ['gguf'],
    builds,
    marketplaceCompatibility: {
      huggingface: {
        tasks: ['text-generation'],
        libraries: ['transformers'],
        formats: ['gguf'],
        languages: ['en', 'zh', 'fr', 'es', 'de', 'ja', 'ko', 'multilingual'],
      },
    },
  },
]

export const workerById = (id: string) => WORKERS.find((worker) => worker.id === id)

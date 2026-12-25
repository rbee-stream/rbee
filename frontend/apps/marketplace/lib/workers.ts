// The workers that a hive can install, with the platforms they are released for.
import { type Backend, type HiveDevice, RELEASED_BUILDS } from '@rbee/client'
import { GITHUB_URL } from './constants'

export interface WorkerBuild {
  backend: Backend
  /** "Linux x86_64, macOS x86_64" */
  platforms: string
  /** What it asks of the device, if that is more than its platform */
  needs?: string
  install: string
}

export interface SiteWorker {
  id: string
  name: string
  description: string
  license: string
  image: string
  source: string
  formats: string[]
  builds: WorkerBuild[]
}

/** How the site shows a backend: its name, and the classes of its badge */
export const BACKENDS: Record<Backend, { label: string; color: string }> = {
  cpu: { label: 'CPU', color: 'border-sky-500/50 text-sky-300' },
  cuda: { label: 'CUDA', color: 'border-green-500/50 text-green-300' },
  metal: { label: 'Metal', color: 'border-violet-500/50 text-violet-300' },
  rocm: { label: 'ROCm', color: 'border-red-500/50 text-red-300' },
}
const OS_LABELS = { linux: 'Linux', macos: 'macOS' }

function buildsOf(kind: (typeof RELEASED_BUILDS)[number]['kind']): WorkerBuild[] {
  const released = RELEASED_BUILDS.filter((build) => build.kind === kind)
  return [...new Set(released.map((build) => build.backend))].map((backend) => {
    const builds = released.filter((build) => build.backend === backend)
    const compute = builds.find((build) => build.min_compute)?.min_compute
    return {
      backend,
      platforms: builds.map((build) => `${OS_LABELS[build.os]} ${build.arch}`).join(', '),
      ...(compute && { needs: `NVIDIA GPU with compute capability ${compute.join('.')} or higher` }),
      ...(builds.some((build) => build.avx2) && { needs: 'On x86_64 a processor with AVX2 and FMA (most since 2013)' }),
      install: `rbee worker install ${backend}`,
    }
  })
}

const builds = buildsOf('llm')

export const WORKERS: SiteWorker[] = [
  {
    id: 'llm-worker-rbee',
    name: 'LLM Worker rbee',
    description: `Candle-based LLM inference worker for text generation and chat. Runs on ${new Intl.ListFormat('en').format(builds.map(({ backend }) => BACKENDS[backend].label))}.`,
    license: 'GPL-3.0-or-later',
    image: '/images/llm-worker-rbee.webp',
    source: `${GITHUB_URL}/tree/development/bin/30_llm_worker_rbee`,
    formats: ['gguf'],
    builds,
  },
]

export const workerById = (id: string) => WORKERS.find((worker) => worker.id === id)

/** What to know before a model is installed on a machine with these devices, if no worker runs on its GPUs */
export function workerWarning(devices: HiveDevice[] = []): string | undefined {
  const unused = devices.filter((device) => device.obstacle)
  const reasons = unused.map(({ name, obstacle }) => `${name}: ${obstacle}`).join('; ')
  if (unused.length > 0 && unused.length === devices.length) return `no worker runs on its devices. ${reasons}.`
  const gpus = devices.filter((device) => device.device_type === 'gpu')
  if (gpus.length === 0 || gpus.some((gpu) => !gpu.obstacle)) return undefined
  return `no worker runs on its ${gpus.map((gpu) => gpu.name).join(', ')}, so models use the CPU. ${reasons}.`
}

/**
 * Largest memory one model can use on a machine: of its biggest GPU that a worker runs on, else the system's.
 * Undefined while the machine has not told its devices, and when no worker runs on any.
 */
export function modelMemory(devices: HiveDevice[] = []): { gb: number; onGpu: boolean } | undefined {
  const used = devices.filter((device) => !device.obstacle)
  if (used.length === 0) return undefined
  const gpus = used.filter((device) => device.device_type === 'gpu')
  const ram = devices.find((device) => device.device_type === 'cpu')?.vram_gb ?? 0
  const vram = Math.max(0, ...gpus.map((gpu) => gpu.vram_gb ?? 0))
  if (vram > 0) return { gb: vram, onGpu: true }
  // Apple Silicon has one memory, which the hive tells with the CPU.
  return { gb: ram, onGpu: gpus.some((gpu) => gpu.backend === 'metal') }
}

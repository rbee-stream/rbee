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

/** Whether a worker of the release runs on this device. The hive decides, and can have a worker of its own build. */
export function runsReleasedWorker({ backend, compute_capability }: HiveDevice): boolean {
  const [major = 0, minor = 0] = (compute_capability ?? '').split('.').map(Number)
  return RELEASED_BUILDS.some(({ backend: released, min_compute }) => {
    if (released !== backend) return false
    if (!min_compute) return true
    return major > min_compute[0] || (major === min_compute[0] && minor >= min_compute[1])
  })
}

/** What to know before a model is installed on a machine with these devices, if no released worker fits its GPUs */
export function workerWarning(devices: HiveDevice[] = []): string | undefined {
  if (devices.length === 0) return undefined
  const runs = devices.filter(runsReleasedWorker)
  if (runs.length === 0) return 'no released worker runs on its devices.'
  const gpus = devices.filter((device) => device.device_type === 'gpu')
  if (gpus.length === 0 || runs.some((device) => device.device_type === 'gpu')) return undefined
  return `no released worker runs on its ${gpus.map((gpu) => gpu.name).join(', ')}, so models use the CPU.`
}

/**
 * Largest memory one model can use on a machine: of its biggest GPU with a released worker, else the system's.
 * Undefined while the machine has not told its devices.
 */
export function modelMemory(devices: HiveDevice[] = []): { gb: number; onGpu: boolean } | undefined {
  if (devices.length === 0) return undefined
  const gpus = devices.filter((device) => device.device_type === 'gpu' && runsReleasedWorker(device))
  const ram = devices.find((device) => device.device_type === 'cpu')?.vram_gb ?? 0
  const vram = Math.max(0, ...gpus.map((gpu) => gpu.vram_gb ?? 0))
  if (vram > 0) return { gb: vram, onGpu: true }
  // Apple Silicon has one memory, which the hive tells with the CPU.
  return { gb: ram, onGpu: gpus.some((gpu) => gpu.backend === 'metal') }
}

import type { Worker } from './types'

export const WORKERS: Worker[] = [
  {
    id: 'llm-worker-rbee',
    implementation: 'rust',
    version: '0.1.1',
    name: 'LLM Worker rbee',
    description:
      'Candle-based LLM inference worker for text generation and chat. Supports CPU, CUDA and Metal acceleration.',
    license: 'GPL-3.0-or-later',
    availability: 'release',
    coverImage: 'https://gwc.rbee.stream/images/llm-worker-rbee.webp',
    readmeUrl: 'https://raw.githubusercontent.com/rbee-stream/rbee/development/bin/30_llm_worker_rbee/README.md',
    variants: [
      {
        backend: 'cpu',
        // Includes macOS on aarch64, which has no prebuilt CPU worker: one variant can not leave out a
        // single combination. The recipe refuses it and names the Metal worker.
        platforms: ['linux', 'macos'],
        architectures: ['x86_64', 'aarch64'],
        pkgbuildUrl: '/pkgbuilds/release/llm-worker-rbee-cpu.PKGBUILD',
        pkgbuildUrlGit: '/pkgbuilds/source/llm-worker-rbee-cpu.PKGBUILD',
        depends: ['gcc'],
        binaryName: 'llm-worker-rbee-cpu',
      },
      {
        backend: 'cuda',
        platforms: ['linux'],
        architectures: ['x86_64'],
        pkgbuildUrl: '/pkgbuilds/release/llm-worker-rbee-cuda.PKGBUILD',
        pkgbuildUrlGit: '/pkgbuilds/source/llm-worker-rbee-cuda.PKGBUILD',
        depends: ['gcc', 'cuda'],
        binaryName: 'llm-worker-rbee-cuda',
      },
      {
        backend: 'metal',
        platforms: ['macos'],
        architectures: ['aarch64'],
        pkgbuildUrl: '/pkgbuilds/release/llm-worker-rbee-metal.PKGBUILD',
        pkgbuildUrlGit: '/pkgbuilds/source/llm-worker-rbee-metal.PKGBUILD',
        depends: ['clang'],
        binaryName: 'llm-worker-rbee-metal',
      },
    ],
    capabilities: {
      supportedFormats: ['gguf'],
      supportsStreaming: true,
      supportsBatching: false,
    },
    marketplaceCompatibility: {
      huggingface: {
        tasks: ['text-generation'],
        libraries: ['transformers'],
        formats: ['gguf'],
        languages: ['en', 'zh', 'fr', 'es', 'de', 'ja', 'ko', 'multilingual'],
        minParameters: 0.1,
        maxParameters: 500,
      },
    },
  },
  {
    id: 'sd-worker-rbee',
    implementation: 'rust',
    version: '0.1.1',
    name: 'SD Worker rbee',
    description:
      'COMING SOON: Candle-based Stable Diffusion inference worker for image generation, with CPU, CUDA and Metal acceleration.',
    license: 'GPL-3.0-or-later',
    availability: 'coming-soon',
    coverImage: 'https://gwc.rbee.stream/images/sd-worker-rbee.webp',
    readmeUrl: 'https://raw.githubusercontent.com/rbee-stream/rbee/development/bin/31_sd_worker_rbee/README.md',
    // No recipes: a 0.1.x hive stops with "PKGBUILD not found".
    variants: [
      { backend: 'cpu', platforms: ['linux', 'macos'], architectures: ['x86_64', 'aarch64'] },
      { backend: 'cuda', platforms: ['linux'], architectures: ['x86_64'] },
      { backend: 'metal', platforms: ['macos'], architectures: ['aarch64'] },
    ],
    capabilities: {
      supportedFormats: ['safetensors'],
      supportsStreaming: true,
      supportsBatching: false,
    },
    marketplaceCompatibility: {
      huggingface: {
        tasks: ['text-to-image'],
        libraries: ['diffusers'],
        formats: ['safetensors'],
        minParameters: 0.5,
        maxParameters: 50,
      },
    },
  },
]

// A catalog entry, as rbee-hive (src/worker_install.rs) and the marketplace site read it.

export interface WorkerVariant {
  backend: 'cpu' | 'cuda' | 'metal'
  platforms: Array<'linux' | 'macos'>
  architectures: Array<'x86_64' | 'aarch64'>
  /** Recipe that downloads the prebuilt binary. */
  pkgbuildUrl?: string
  /** Recipe that builds from source. */
  pkgbuildUrlGit?: string
  depends?: string[]
  /** File name of the installed binary. */
  binaryName?: string
}

export interface Worker {
  id: string
  implementation: 'rust'
  version: string
  name: string
  description: string
  license: string
  availability: 'release' | 'coming-soon'
  coverImage: string
  readmeUrl: string
  /** A hive installs the first variant with the wanted backend, so list each backend once. */
  variants: WorkerVariant[]
  capabilities: {
    supportedFormats: string[]
    supportsStreaming: boolean
    supportsBatching: boolean
  }
  /** Which HuggingFace models the site offers for this worker. */
  marketplaceCompatibility: {
    huggingface: {
      tasks: string[]
      libraries: string[]
      formats: string[]
      languages?: string[]
      /** Model size in billions of parameters. */
      minParameters: number
      maxParameters: number
    }
  }
}

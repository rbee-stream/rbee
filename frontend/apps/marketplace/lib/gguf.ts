// The GGUF files of a repository: which of them a hive can load, and which one to install.
// The site sends "org/repo:file.gguf" to the hive, so the size of the download is known before it starts.
import { SUPPORTED_ARCHITECTURES } from '@rbee/client'

export interface GgufFile {
  /** Path in the repository, with its folder */
  path: string
  /** Bytes */
  size: number
  /** Quantization label, e.g. "Q4_K_M", or null if the name doesn't say. */
  quant: string | null
}

export interface GgufFiles {
  /** Smallest first */
  whole: GgufFile[]
  /** Labels of the versions that exist only in parts, which no worker loads */
  split: string[]
}

/** Models of an architecture. A new one in the contract needs a line here. */
const FAMILIES: Record<(typeof SUPPORTED_ARCHITECTURES)[number], string> = {
  llama: 'Llama and Mistral',
  qwen2: 'Qwen 2 and 2.5',
  phi3: 'Phi 3',
  gemma3: 'Gemma 3',
}

/** "Llama and Mistral, Qwen 2 and 2.5, Phi 3, Gemma 3" */
export const SUPPORTED_FAMILIES = SUPPORTED_ARCHITECTURES.map((architecture) => FAMILIES[architecture]).join(', ')

/** Whether a worker can run it. One that HuggingFace does not tell is not known to be unsupported. */
export function isSupported(architecture: string | undefined): boolean {
  return architecture === undefined || (SUPPORTED_ARCHITECTURES as readonly string[]).includes(architecture)
}

/** Best size/quality trade-off first. */
const QUANT_PREFERENCE = [
  'Q4_K_M',
  'Q4_K_S',
  'Q5_K_M',
  'Q4_0',
  'Q5_K_S',
  'Q5_0',
  'Q6_K',
  'Q8_0',
  'Q3_K_M',
  'F16',
  'BF16',
]

const QUANT_RE = /[-_.](I?Q\d(?:_[A-Z0-9]+)*|BF16|F16|F32)$/i
const PART_RE = /-\d+-of-\d+\.gguf$/i
/** Beside the models stand vision projectors and the data that quantizations were made with. */
const NOT_A_MODEL = /mmproj|imatrix(_unsloth)?\.gguf$/i

const nameOf = (path: string) => path.split('/').pop() ?? path

export function quantOf(path: string): string | null {
  const match = nameOf(path)
    .replace(/\.gguf$/i, '')
    .match(QUANT_RE)
  return match?.[1]?.toUpperCase() ?? null
}

/** The quantization, or the name of the file without its ending */
const labelOf = (path: string) => quantOf(path) ?? nameOf(path).replace(/\.gguf$/i, '')

export function ggufFilesOf(files: { path: string; size: number }[]): GgufFiles {
  const models = files.filter(({ path }) => /\.gguf$/i.test(path) && !NOT_A_MODEL.test(nameOf(path)))
  const whole = models
    .filter(({ path }) => !PART_RE.test(path))
    .map(({ path, size }) => ({ path, size, quant: quantOf(path) }))
    .sort((a, b) => a.size - b.size)
  const offered = new Set(whole.map(({ path }) => labelOf(path)))
  const parts = models.filter(({ path }) => PART_RE.test(path))
  const split = new Set(parts.map(({ path }) => labelOf(path.replace(PART_RE, ''))))
  return { whole, split: [...split].filter((label) => !offered.has(label)) }
}

export interface Obstacle {
  kind: 'architecture' | 'unknown' | 'no-gguf' | 'split'
  message: string
}

/** Why a repository can not be installed. `files` is null when they could not be loaded. */
export function obstacleTo(architecture: string | undefined, files: GgufFiles | null): Obstacle | undefined {
  if (!isSupported(architecture)) {
    return {
      kind: 'architecture',
      message: `rbee stream can’t run this model: its architecture is ${architecture}. The models it runs are ${SUPPORTED_FAMILIES}.`,
    }
  }
  if (files === null) {
    return { kind: 'unknown', message: 'Could not load the list of files from HuggingFace. Try again in a minute.' }
  }
  if (files.whole.length > 0) return undefined
  if (files.split.length > 0) {
    return {
      kind: 'split',
      message: `The GGUF files here are split into parts (${files.split.join(', ')}), and rbee loads only whole files.`,
    }
  }
  return {
    kind: 'no-gguf',
    message: 'rbee stream installs models in GGUF format, and this repository has no GGUF files.',
  }
}

/** Address of a search for other repositories of the same model */
export function otherVersionsHref(modelId: string): string {
  const name = nameOf(modelId).replace(/-GGUF$/i, '')
  return `/models/huggingface?search=${encodeURIComponent(name)}`
}

const rank = (file: GgufFile) => {
  const i = file.quant ? QUANT_PREFERENCE.indexOf(file.quant) : -1
  return i === -1 ? QUANT_PREFERENCE.length : i
}

/** Memory needed to run a GGUF file: the weights plus room for context. */
export const memoryForGb = ({ size }: Pick<GgufFile, 'size'>) => Math.round((size / 1024 ** 3 + 1.5) * 10) / 10

/** Preferred file that fits in `memoryGb` (any size when omitted); the smallest one if none fits. */
export function pickGgufFile(files: GgufFile[], memoryGb?: number): GgufFile | undefined {
  const fitting = memoryGb === undefined ? files : files.filter((f) => memoryForGb(f) <= memoryGb)
  const pool = fitting.length > 0 ? fitting : files.slice(0, 1)
  return [...pool].sort((a, b) => rank(a) - rank(b) || a.size - b.size)[0]
}

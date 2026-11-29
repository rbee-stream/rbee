// Choosing which GGUF file of a HuggingFace repo to install.
// The website picks the exact file and sends "org/repo:file.gguf" to the hive, so the choice
// doesn't depend on how a repo capitalises its filenames, and the download size is known.

export interface GgufFile {
  path: string
  /** Bytes */
  size: number
  /** Quantization label, e.g. "Q4_K_M", or null if the name doesn't say. */
  quant: string | null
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

const QUANT_RE = /(I?Q\d(?:_[A-Z0-9]+)*|BF16|F16|F32)/i

export function quantOf(path: string): string | null {
  const name = path.split('/').pop() ?? path
  const match = name.replace(/\.gguf$/i, '').match(new RegExp(`[-_.]${QUANT_RE.source}$`, 'i'))
  return match?.[1]?.toUpperCase() ?? null
}

/** GGUF model files at the top of a repo, without split parts or vision projectors. */
export async function fetchGgufFiles(repoId: string): Promise<GgufFile[]> {
  const res = await fetch(`https://huggingface.co/api/models/${repoId}/tree/main`, { next: { revalidate: 3600 } })
  if (!res.ok) return []
  const entries = (await res.json()) as { type: string; path: string; size?: number }[]
  return entries
    .filter(
      (e) =>
        e.type === 'file' &&
        /\.gguf$/i.test(e.path) &&
        !/-\d{5}-of-\d{5}\.gguf$/i.test(e.path) &&
        !/mmproj/i.test(e.path),
    )
    .map((e) => ({ path: e.path, size: e.size ?? 0, quant: quantOf(e.path) }))
    .sort((a, b) => a.size - b.size)
}

const rank = (f: GgufFile) => {
  const i = f.quant ? QUANT_PREFERENCE.indexOf(f.quant) : -1
  return i === -1 ? QUANT_PREFERENCE.length : i
}

/** Memory needed to run a GGUF file: the weights plus room for context. */
export const memoryForGb = (f: GgufFile) => Math.round((f.size / 1024 ** 3 + 1.5) * 10) / 10

/** Preferred file that fits in `memoryGb` (any size when omitted); the smallest one if none fits. */
export function pickGgufFile(files: GgufFile[], memoryGb?: number): GgufFile | undefined {
  const fitting = memoryGb === undefined ? files : files.filter((f) => memoryForGb(f) <= memoryGb)
  const pool = fitting.length > 0 ? fitting : files.slice(0, 1)
  return [...pool].sort((a, b) => rank(a) - rank(b) || a.size - b.size)[0]
}

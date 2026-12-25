// Which GGUF file of a repository is meant. The same rule as in crates/contract/src/gguf_file.rs; both are tested
// against fixtures/gguf_files.json.
import { NOT_A_MODEL, PREFERRED_QUANTS } from './generated'

export const nameOf = (path: string) => path.split('/').pop() ?? path

const PART = /(^|[-/])\d+-of-\d+\.gguf$/i

/** Whether this is a part of a split model, which no worker loads */
export const isSplitPart = (path: string) => PART.test(path)

/** What the parts of a split model have in common: their path without the number, or their folder if that is all */
export const splitModelOf = (path: string) => path.replace(PART, '') || path

/** Whether this is a GGUF file with a model, or a part of one, and not what stands beside a model */
export function isModelFile(path: string): boolean {
  const name = nameOf(path).toLowerCase()
  return name.endsWith('.gguf') && !NOT_A_MODEL.some((mark) => name.includes(mark))
}

const QUANT = /(?:^|_)(I?Q\d(?:_[A-Z0-9]+)*|BF16|F16|F32)$/

/** The quantization in the name of a file, e.g. "Q4_K_M": the last word that is one. */
export function quantOf(path: string): string | null {
  const words = nameOf(path)
    .replace(/\.gguf$/i, '')
    .toUpperCase()
    .split(/[-.]/)
  for (const word of words.reverse()) {
    const quant = QUANT.exec(word)?.[1]
    if (quant) return quant
  }
  return null
}

const rank = (path: string) => (PREFERRED_QUANTS as readonly (string | null)[]).indexOf(quantOf(path))

/**
 * The file that a hive takes when only its repository is named, of all paths there: the first of the preferred
 * quantizations, and of several with that the one with the shortest path. Else the only one, or null.
 */
export function chooseFile(paths: string[]): string | null {
  const whole = paths.filter((path) => isModelFile(path) && !isSplitPart(path))
  const [best] = whole
    .filter((path) => rank(path) >= 0)
    .sort((a, b) => rank(a) - rank(b) || a.length - b.length || (a < b ? -1 : 1))
  return best ?? (whole.length === 1 ? (whole[0] ?? null) : null)
}

import { existsSync, readdirSync, readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import app from '../src/index'
import type { Worker } from '../src/types'
// What the live catalog served on 2026-12-24: every worker and variant, without the fields that neither
// the hive of release v0.1.1 (src/worker_install.rs, src/operations/worker.rs) nor the marketplace site reads.
import sample from './v0.1.1/catalog.json'

const PUBLIC = new URL('../public', import.meta.url).pathname
const served = async (path: string) => (await (await app.request(path)).json()) as any
const list = async (): Promise<Worker[]> => (await served('/workers')).workers

// What the frozen catalog leaves out of that answer on purpose: the workers without source, the ROCm
// variants, and everything a hive needs to install the image worker.
const kept: any[] = sample.workers
  .filter((w) => ['llm-worker-rbee', 'sd-worker-rbee'].includes(w.id))
  .map((w) => ({
    ...w,
    variants: w.variants
      .filter((v) => v.backend !== 'rocm')
      .map(({ depends, pkgbuildUrl, pkgbuildUrlGit, binaryName, ...rest }) =>
        w.id === 'sd-worker-rbee' ? rest : { ...rest, depends, pkgbuildUrl, pkgbuildUrlGit, binaryName },
      ),
  }))

/** Every field of the sample is there with the same type; array elements are held against the sample's first. */
function expectShape(actual: any, expected: any, path: string) {
  if (Array.isArray(expected)) {
    expect(Array.isArray(actual) && actual.length > 0, path).toBe(true)
    for (const element of actual) expectShape(element, expected[0], `${path}[]`)
  } else if (typeof expected === 'object') {
    expect(actual, path).toBeTypeOf('object')
    for (const key of Object.keys(expected)) expectShape(actual[key], expected[key], `${path}.${key}`)
  } else {
    expect(actual, path).toBeTypeOf(typeof expected)
  }
}

describe('fields read outside this repository', () => {
  it('lists only the workers that are kept', async () => {
    expect((await list()).map((w) => w.id)).toEqual(kept.map((w) => w.id))
  })

  it.each(kept)('gives the same variants for $id', async ({ id, variants }) => {
    expect((await served(`/workers/${id}`)).variants).toEqual(variants)
  })

  it.each(kept)('keeps every field of $id in its shape', async (expected) => {
    for (const worker of [await served(`/workers/${expected.id}`), (await list()).find((w) => w.id === expected.id)]) {
      expectShape(worker, expected, expected.id)
    }
  })
})

describe('recipes', () => {
  it('exist for every path in the catalog', async () => {
    for (const { variants } of await list()) {
      for (const path of variants.flatMap((v) => [v.pkgbuildUrl, v.pkgbuildUrlGit])) {
        if (path) expect(existsSync(PUBLIC + path), path).toBe(true)
      }
    }
  })

  it('list each backend once, because the 0.1.1 hive takes the first match', async () => {
    for (const { variants } of await list()) {
      const backends = variants.map((v) => v.backend)
      expect(new Set(backends).size).toBe(backends.length)
    }
  })

  it.each(['release', 'source'])('in %s/ stay at v0.1.1', (folder) => {
    const files = readdirSync(`${PUBLIC}/pkgbuilds/${folder}`)
    expect(files.length).toBeGreaterThan(0)
    for (const file of files) {
      const recipe = readFileSync(`${PUBLIC}/pkgbuilds/${folder}/${file}`, 'utf8')
      expect(recipe, file).not.toMatch(/latest|ls-remote/)
      expect(recipe, file).toContain(folder === 'release' ? '/releases/download/v0.1.1"' : '{RBEE_WORKER_REF:-v0.1.1}')
    }
  })

  it('offer an image worker without install steps', async () => {
    const worker: Worker = await served('/workers/sd-worker-rbee')
    expect(worker.availability).toBe('coming-soon')
    expect(worker.variants.some((v) => v.pkgbuildUrl || v.pkgbuildUrlGit)).toBe(false)
  })
})

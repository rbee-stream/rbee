import { existsSync, readdirSync, readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import app from '../src/index'
import type { Worker } from '../src/types'

const PUBLIC = new URL('../public', import.meta.url).pathname
const served = async (path: string) => (await (await app.request(path)).json()) as any
const list = async (): Promise<Worker[]> => (await served('/workers')).workers

describe('recipes', () => {
  it('exist for every path in the catalog', async () => {
    for (const { variants } of await list()) {
      for (const path of variants.flatMap((v) => [v.pkgbuildUrl, v.pkgbuildUrlGit])) {
        if (path) expect(existsSync(PUBLIC + path), path).toBe(true)
      }
    }
  })

  it('list each backend once, because a hive takes the first match', async () => {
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

import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import { afterEach, beforeEach, expect, it } from 'vitest'
import { WORKERS } from '../src/data'

const PUBLIC = new URL('../public', import.meta.url).pathname
const RELEASE = 'https://github.com/rbee-stream/rbee/releases/download/v0.1.1'
const released = readFileSync(new URL('./v0.1.1/SHA256SUMS', import.meta.url).pathname, 'utf8')
  .trim()
  .split('\n')
  .map((line) => line.split(/\s+/)[1])

let dir: string
beforeEach(() => {
  dir = mkdtempSync(join(tmpdir(), 'recipe-'))
  mkdirSync(`${dir}/bin`)
})
afterEach(() => rmSync(dir, { recursive: true }))

const tool = (name: string, script: string) => writeFileSync(`${dir}/bin/${name}`, `#!/bin/sh\n${script}\n`, { mode: 0o755 })

/** Runs a recipe's build() as rbee-hive does, on a pretended machine, and returns the addresses it downloads. */
function downloads(recipe: string, os: string, arch: string): string[] {
  tool('uname', `[ "$1" = -s ] && echo ${os === 'macos' ? 'Darwin' : 'Linux'} || echo ${arch}`)
  tool('curl', `echo "$2" >> "${dir}/urls"; touch "$4"`)
  tool('grep', 'echo "same  file"')
  tool('sha256sum', 'echo "same  file"')
  tool('tar', ':')
  execFileSync('bash', ['-euc', `source "$1"; build`, 'bash', PUBLIC + recipe], {
    env: { PATH: `${dir}/bin:${process.env.PATH}`, srcdir: `${dir}/src`, pkgdir: `${dir}/pkg` },
    stdio: 'pipe',
  })
  return readFileSync(`${dir}/urls`, 'utf8').trim().split('\n')
}

const prebuilt = WORKERS.flatMap((w) => w.variants)
  .filter((v) => v.pkgbuildUrl)
  .flatMap((v) => v.platforms.flatMap((os) => v.architectures.map((arch) => ({ recipe: v.pkgbuildUrl!, os, arch }))))

const isAppleCpu = (t: (typeof prebuilt)[number]) => t.recipe.includes('-cpu') && t.os === 'macos' && t.arch === 'aarch64'

it.each(prebuilt.filter((t) => !isAppleCpu(t)))('$recipe on $os $arch downloads a file of v0.1.1', ({ recipe, os, arch }) => {
  const [tarball, sums] = downloads(recipe, os, arch)
  expect(sums).toBe(`${RELEASE}/SHA256SUMS`)
  expect(released.map((name) => `${RELEASE}/${name}`)).toContain(tarball)
})

it('the CPU recipe names the Metal worker on Apple Silicon', () => {
  const [target] = prebuilt.filter(isAppleCpu)
  expect(() => downloads(target!.recipe, target!.os, target!.arch)).toThrow(/install llm-worker-rbee-metal/)
})

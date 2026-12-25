import { type HiveDevice, RELEASED_BUILDS } from '@rbee/client'
import capabilities from '@rbee/client/fixtures/capabilities.json'
import { expect, it } from 'vitest'
import { renderMarkdownPage } from './markdown-pages'
import { modelMemory, WORKERS, workerById, workerWarning } from './workers'

it('names every released build and no other', () => {
  const named = WORKERS.flatMap((worker) =>
    worker.builds.flatMap((build) => build.platforms.split(', ').map((platform) => `${build.backend} ${platform}`)),
  )
  const os = { linux: 'Linux', macos: 'macOS' }
  expect(named.sort()).toEqual(RELEASED_BUILDS.map((b) => `${b.backend} ${os[b.os]} ${b.arch}`).sort())
})

it('tells what a GPU needs', () => {
  const cuda = workerById('llm-worker-rbee')?.builds.find((build) => build.backend === 'cuda')
  expect(cuda).toMatchObject({
    needs: 'NVIDIA GPU with compute capability 8.0 or higher',
    install: 'rbee worker install cuda',
  })
})

it('tells which processor the CPU worker needs', () => {
  const cpu = workerById('llm-worker-rbee')?.builds.find((build) => build.backend === 'cpu')
  expect(cpu?.platforms).toContain('Linux x86_64')
  expect(cpu?.needs).toContain('On x86_64 a processor with AVX2 and FMA')
})

it('has the install lines in Markdown, and no page for another worker', async () => {
  const page = await renderMarkdownPage(new URL('https://rbee.stream/workers/llm-worker-rbee'))
  expect(page?.markdown).toContain('rbee worker install metal')
  expect(page?.markdown).toContain('macOS aarch64')
  expect(page?.markdown).toContain('| CUDA ')
  expect(await renderMarkdownPage(new URL('https://rbee.stream/workers/sd-worker-rbee'))).toBeNull()
})

it('counts only the memory of GPUs that a released worker runs on', () => {
  const [gpu, cpu] = capabilities.devices as HiveDevice[]
  if (!gpu || !cpu) throw new Error('the recorded machine has a GPU and a CPU')
  expect(modelMemory([gpu, cpu])).toEqual({ gb: 24, onGpu: true })
  expect(workerWarning([gpu, cpu])).toBeUndefined()
  expect(workerWarning([cpu])).toBeUndefined()
  const old = { ...gpu, compute_capability: '6.1' }
  expect(modelMemory([old, cpu])).toEqual({ gb: 62, onGpu: false })
  expect(workerWarning([old, cpu])).toContain('RTX 3090, so models use the CPU')
  expect(workerWarning([old])).toContain('no released worker')
  expect(modelMemory([])).toBeUndefined()
  const metal: HiveDevice = { ...gpu, backend: 'metal', vram_gb: null, compute_capability: null }
  expect(modelMemory([metal, cpu])).toEqual({ gb: 62, onGpu: true })
})

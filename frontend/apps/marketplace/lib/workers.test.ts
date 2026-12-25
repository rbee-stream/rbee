import { RELEASED_BUILDS } from '@rbee/client'
import { expect, it } from 'vitest'
import { renderMarkdownPage } from './markdown-pages'
import { WORKERS, workerById } from './workers'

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

it('has the install lines in Markdown, and no page for another worker', async () => {
  const page = await renderMarkdownPage(new URL('https://rbee.stream/workers/llm-worker-rbee'))
  expect(page?.body).toContain('rbee worker install metal')
  expect(page?.body).toContain('macOS aarch64')
  expect(await renderMarkdownPage(new URL('https://rbee.stream/workers/sd-worker-rbee'))).toBeNull()
})

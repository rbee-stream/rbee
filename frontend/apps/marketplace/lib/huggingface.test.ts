import { afterEach, describe, expect, it, vi } from 'vitest'
import HuggingFaceModelDetailPage, { generateMetadata } from '@/app/models/huggingface/[slug]/page'
import { loadCatalog } from './catalog'
import { civitaiId, fetchCivitAIModels } from './civitai'
import { shellWord } from './commands'
import recorded from './fixtures/huggingface.json'
import { ggufFilesOf, memoryForGb, obstacleTo, otherVersionsHref, pickGgufFile } from './gguf'
import { fetchGgufFiles, fetchModel, fetchModels, huggingFaceId, modelsUrl, withoutFrontMatter } from './huggingface'
import { EVERYTHING, type HuggingFaceSearch, readSearch, writeSearch } from './huggingface-search'
import { renderMarkdownPage } from './markdown-pages'
import { UpstreamError, withUnavailableStatus } from './upstream'

afterEach(() => {
  vi.unstubAllGlobals()
  vi.restoreAllMocks()
})

/** Answers every request with the first answer whose key is in its address, else with 404. */
function answer(answers: Record<string, () => Response>) {
  const asked: string[] = []
  vi.stubGlobal('fetch', async (url: string) => {
    asked.push(url)
    const key = Object.keys(answers).find((part) => url.includes(part))
    return key ? (answers[key]?.() as Response) : new Response('', { status: 404 })
  })
  return asked
}
const refused = (status: number) => () => new Response('', { status })
const page = (path: string) => renderMarkdownPage(new URL(`https://rbee.stream${path}`))

it('takes the front matter off a README by whole lines, and nothing else', () => {
  expect(withoutFrontMatter('---\nbase: foo---bar\nlicense: mit\n---\n# Model\n\n---\nend')).toBe('# Model\n\n---\nend')
  expect(withoutFrontMatter('---\r\nlicense: mit\r\n---\r\n# Model')).toBe('# Model')
  expect(withoutFrontMatter('---\n---\n# Model')).toBe('# Model')
  const rule = '---\n\nText\n\n| a |\n|---|\n| b |\n'
  expect(withoutFrontMatter(rule)).toBe(rule)
})

describe('the search', () => {
  const full: HuggingFaceSearch = { search: 'llama 3', sort: 'trending', languages: ['en', 'fr'] }

  it('survives the way to the address and back', () => {
    for (const search of [full, EVERYTHING, { ...EVERYTHING, search: 'a&b=c ' }]) {
      expect(readSearch(new URLSearchParams(writeSearch(search)))).toEqual(search)
    }
    expect(writeSearch(EVERYTHING)).toBe('')
  })

  it('leaves out what is not offered', () => {
    expect(readSearch(new URLSearchParams('sort=toString&languages=xx,de'))).toEqual({
      ...EVERYTHING,
      languages: ['de'],
    })
  })

  it('always asks for GGUF, and sends every filter', () => {
    for (const search of [EVERYTHING, full, { ...EVERYTHING, search: 'x' }]) {
      expect(new URL(modelsUrl(search)).searchParams.getAll('filter')).toEqual(['gguf', ...search.languages])
    }
    const sent = new URL(modelsUrl(full)).searchParams
    expect(sent.get('search')).toBe('llama 3')
    expect(sent.get('sort')).toBe('trendingScore')
  })

  it('is what the link to other versions opens', () => {
    const { searchParams } = new URL(otherVersionsHref('meta-llama/Llama-3.1-8B'), 'https://rbee.stream')
    expect(readSearch(searchParams).search).toBe('Llama-3.1-8B')
  })
})

describe('models of HuggingFace', () => {
  it('come with the next page of the Link header', async () => {
    const { link, models } = recorded.trending
    answer({ 'api/models?': () => Response.json(models, { headers: { link } }) })
    const page = await fetchModels(modelsUrl(EVERYTHING))
    expect(page.models.map((model) => model.id)).toEqual(models.map((model) => model.id))
    expect(new URL(page.next ?? '').searchParams.get('cursor')).toMatch(/^eyI/)
    answer({ 'api/models?': () => Response.json([]) })
    expect(await fetchModels(modelsUrl(EVERYTHING))).toEqual({ models: [] })
  })

  it('are an error when HuggingFace fails or can not be reached', async () => {
    answer({ 'api/models': refused(500) })
    await expect(fetchModels(modelsUrl(EVERYTHING))).rejects.toMatchObject({ status: 500 })
    vi.stubGlobal('fetch', async () => {
      throw new TypeError('fetch failed')
    })
    await expect(fetchModels(modelsUrl(EVERYTHING))).rejects.toBeInstanceOf(UpstreamError)
  })

  it('are gated or adult, which are two things', async () => {
    answer({ google: () => Response.json(recorded.gated.model) })
    expect(await fetchModel('google/x')).toMatchObject({ gated: true, adult: false, license: 'gemma' })
    answer({ 'a/b': () => Response.json({ id: 'a/b', gated: false, tags: ['not-for-all-audiences'] }) })
    expect(await fetchModel('a/b')).toMatchObject({ gated: false, adult: true })
  })

  it('have no license, date or architecture when HuggingFace tells none', async () => {
    answer({ '/tree/': () => Response.json([]), 'a/b': () => Response.json({ id: 'a/b' }) })
    const model = await fetchModel('a/b')
    for (const key of ['license', 'createdAt', 'updatedAt', 'architecture']) expect(model).not.toHaveProperty(key)
    const markdown = (await page('/models/huggingface/a%2Fb'))?.markdown
    expect(markdown).toContain('| License | — |')
    expect(markdown).toContain('| Last modified | — |')
  })
})

describe('GGUF files', () => {
  it('give the size of an 8x7B model, not its name', async () => {
    answer({ '/tree/': () => Response.json(recorded.mixtral.tree) })
    const files = await fetchGgufFiles(recorded.mixtral.model.id)
    const q4 = files.whole.find((file) => file.quant === 'Q4_0')
    expect(q4?.size).toBe(26441533376)
    expect(q4 && memoryForGb(q4)).toBe(26.1)
  })

  it('are found in folders, on every page of the list', async () => {
    const link = '<https://huggingface.co/api/models/a/b/tree/main?cursor=2>; rel="next"'
    const asked = answer({
      'cursor=2': () => Response.json([{ type: 'file', path: 'gguf/model-Q4_K_M.gguf', size: 5 }]),
      '/tree/': () => Response.json([{ type: 'directory', path: 'gguf', size: 0 }], { headers: { link } }),
    })
    expect((await fetchGgufFiles('a/b')).whole.map((file) => file.path)).toEqual(['gguf/model-Q4_K_M.gguf'])
    expect(asked[0]).toContain('recursive=true')
  })

  it('that exist only in parts are told and not offered', () => {
    const coder = ggufFilesOf(recorded.coder.tree)
    expect(coder.split).toEqual(['Q5_0'])
    expect(coder.whole).toHaveLength(8)
    expect(pickGgufFile(coder.whole)?.quant).toBe('Q4_K_M')
    const deepseek = ggufFilesOf(recorded.deepseek.tree)
    expect(deepseek).toEqual({ whole: [], split: ['BF16', 'Q2_K_XL'] })
    expect(obstacleTo('llama', deepseek)?.kind).toBe('split')
  })

  it.each([
    ['Q4_K_M/00001-of-00002.gguf', 'Q4_K_M'],
    ['big/00001-of-00002.gguf', 'big'],
    ['Q4_K_M/big-00001-of-00002.gguf', 'big'],
    ['00001-of-00002.gguf', '00001-of-00002'],
  ])('that exist only in parts have a name: %s', (path, label) => {
    expect(ggufFilesOf([{ path, size: 1 }])).toEqual({ whole: [], split: [label] })
  })

  it('leave out what stands beside a model', () => {
    expect(ggufFilesOf(recorded.gated.tree).whole.map((file) => file.path)).toEqual(['gemma-3-4b-it-q4_0.gguf'])
  })

  it('are recommended as a hive chooses, among those that fit', () => {
    const files = ['a-Q8_0.gguf', 'a-Q4_K_S.gguf', 'a-IQ2_M.gguf', 'mmproj-F16.gguf']
    const { whole } = ggufFilesOf(files.map((path, i) => ({ path, size: (4 - i) * 1024 ** 3 })))
    expect(pickGgufFile(whole)?.path).toBe('a-Q4_K_S.gguf')
    expect(pickGgufFile(whole, 3.5)?.path).toBe('a-IQ2_M.gguf')
    expect(pickGgufFile(whole, 1)?.path).toBe('a-IQ2_M.gguf')
    // A hive would ask here.
    const unknown = [
      { path: 'b-IQ3_M.gguf', size: 3 },
      { path: 'b-IQ2_M.gguf', size: 2 },
    ]
    expect(pickGgufFile(ggufFilesOf(unknown).whole)?.path).toBe('b-IQ2_M.gguf')
  })

  it('that could not be loaded are not "none"', () => {
    expect(obstacleTo('llama', null)?.kind).toBe('unknown')
    expect(obstacleTo('llama', { whole: [], split: [] })?.kind).toBe('no-gguf')
    expect(obstacleTo('gemma4', null)?.kind).toBe('architecture')
  })
})

describe('the catalog', () => {
  const popular = [
    { id: 'x/runs-GGUF', gguf: { architecture: 'llama' }, gated: 'manual', tags: [] },
    { id: 'x/other-GGUF', gguf: { architecture: 'gemma4' }, tags: [] },
    { id: 'x/adult-GGUF', gguf: { architecture: 'llama' }, tags: ['not-for-all-audiences'] },
    { id: 'x/split-GGUF', gguf: { architecture: 'llama' }, tags: [] },
  ]

  it('offers only what a hive can install, with the sizes of the files', async () => {
    answer({
      'api/models?': () => Response.json(popular),
      'x/runs-GGUF/tree': () => Response.json(recorded.mixtral.tree),
      'x/split-GGUF/tree': () => Response.json(recorded.deepseek.tree),
    })
    vi.spyOn(console, 'error').mockImplementation(() => {})
    const { models, failed } = await loadCatalog()
    expect(failed).toBe(false)
    const found = models.filter((model) => model.org === 'x')
    expect(found.map((model) => model.id)).toEqual(['x/runs-GGUF'])
    expect(found[0]).toMatchObject({
      gated: true,
      size: { file: 'mixtral-8x7b-instruct-v0.1.Q4_K_M.gguf', bytes: 26441533376 },
    })
    // Their files could not be loaded.
    expect(models.filter((model) => model.org !== 'x').every((model) => !model.size)).toBe(true)
  })

  it('says when the popular models are missing', async () => {
    answer({ '/tree/': () => Response.json(recorded.mixtral.tree), 'api/models?': refused(500) })
    vi.spyOn(console, 'error').mockImplementation(() => {})
    const { models, failed } = await loadCatalog()
    expect(failed).toBe(true)
    expect(models.length).toBeGreaterThan(0)
  })
})

describe('slugs', () => {
  it('of HuggingFace are org/repo', () => {
    expect(huggingFaceId('Qwen%2FQwen2.5-7B')).toBe('Qwen/Qwen2.5-7B')
    expect(huggingFaceId('Qwen/Qwen2.5-7B')).toBe('Qwen/Qwen2.5-7B')
    for (const slug of ['Qwen', 'a%2Fb%2Fc', '..%2Fx', 'a%2F', '%', 'a%2Fb%3Fx=1'])
      expect(huggingFaceId(slug)).toBeNull()
  })

  it('of CivitAI are a number and maybe a name', () => {
    expect(civitaiId('4384')).toBe(4384)
    expect(civitaiId('4384-dreamshaper')).toBe(4384)
    for (const slug of ['dreamshaper', '4384dreamshaper', '-4384', '']) expect(civitaiId(slug)).toBeNull()
  })

  it('that are none ask nobody and are 404', async () => {
    const asked = answer({})
    const props = { params: Promise.resolve({ slug: 'Qwen' }) }
    await expect(HuggingFaceModelDetailPage(props)).rejects.toMatchObject({ digest: 'NEXT_HTTP_ERROR_FALLBACK;404' })
    expect(await page('/models/huggingface/Qwen')).toBeNull()
    expect(await page('/models/civitai/12abc')).toBeNull()
    expect(asked).toEqual([])
  })
})

describe('an outage', () => {
  const props = { params: Promise.resolve({ slug: 'a%2Fb' }) }

  it('is no 404, but a repository that does not exist is', async () => {
    answer({ 'api/models': refused(500) })
    await expect(HuggingFaceModelDetailPage(props)).rejects.toBeInstanceOf(UpstreamError)
    await expect(generateMetadata(props)).rejects.toBeInstanceOf(UpstreamError)
    await expect(page('/models/huggingface/a%2Fb')).rejects.toBeInstanceOf(UpstreamError)
    // What HuggingFace answers for an unknown repository
    answer({ 'api/models': refused(401) })
    await expect(HuggingFaceModelDetailPage(props)).rejects.toMatchObject({ digest: 'NEXT_HTTP_ERROR_FALLBACK;404' })
    expect(await page('/models/huggingface/a%2Fb')).toBeNull()
  })

  it('makes the answer of the Worker a 503', async () => {
    const { digest } = new UpstreamError('HuggingFace', 500)
    const answered = await withUnavailableStatus(new Response(`<template data-dgst="${digest}">`, { status: 500 }))
    expect(answered.status).toBe(503)
    expect(answered.headers.get('retry-after')).toBe('60')
    expect(await answered.text()).toContain(digest)
    expect((await withUnavailableStatus(new Response('other', { status: 500 }))).status).toBe(500)
    expect((await withUnavailableStatus(new Response(digest))).status).toBe(200)
  })
})

it('sends every type and base model to CivitAI', async () => {
  const asked = answer({ 'api/v1/models?': () => Response.json({ items: [] }) })
  await fetchCivitAIModels({ types: ['Checkpoint', 'LORA'], baseModels: ['SDXL 1.0', 'Pony'] })
  const sent = new URL(asked[0] ?? '').searchParams
  expect(sent.getAll('types')).toEqual(['Checkpoint', 'LORA'])
  expect(sent.getAll('baseModels')).toEqual(['SDXL 1.0', 'Pony'])
})

it('tells an agent why a model can not be installed, and no command', async () => {
  answer({
    '/tree/': () => Response.json(recorded.deepseek.tree),
    'api/models/a/b': () => Response.json({ id: 'a/b', gguf: { architecture: 'deepseek2' } }),
  })
  const markdown = (await page('/models/huggingface/a%2Fb'))?.markdown
  expect(markdown).toContain('its architecture is deepseek2')
  expect(markdown).not.toContain('rbee model')
})

it('quotes a file name that a shell would read as more than a name', async () => {
  answer({
    '/tree/': () => Response.json([{ path: "it's $(id) Q4_K_M.gguf", size: 4e9 }]),
    'api/models/a/b': () => Response.json({ id: 'a/b', gguf: { architecture: 'llama' } }),
    'api/models?': () => Response.json([]),
  })
  const quoted = "'a/b:it'\\''s $(id) Q4_K_M.gguf'"
  const markdown = (await page('/models/huggingface/a%2Fb'))?.markdown
  expect(markdown).toContain(`rbee model --hive <hive> download ${quoted}\n`)
  expect(markdown).toContain(`rbee worker --hive <hive> spawn --model ${quoted}\n`)
  expect((await page('/models'))?.markdown).toContain(":it'\\''s $(id) Q4_K_M.gguf'`")
  expect(shellWord('a/b:gguf/model-Q4_K_M.gguf')).toBe('a/b:gguf/model-Q4_K_M.gguf')
})

it('has one title and description for a page and its Markdown', async () => {
  answer({ '/tree/': () => Response.json([]), 'api/models/': () => Response.json(recorded.gated.model) })
  const metadata = await generateMetadata({ params: Promise.resolve({ slug: 'a%2Fb' }) })
  const markdown = (await page('/models/huggingface/a%2Fb'))?.markdown
  expect(metadata.description).toBeTruthy()
  expect(markdown).toContain(`description: ${JSON.stringify(metadata.description)}`)
  expect(markdown).toContain(`url: https://rbee.stream${metadata.alternates?.canonical}`)
})

// Markdown written for AI agents, for the pages whose HTML is mostly cards, filters and browser-only
// controls: the model catalog, model pages and worker pages. Built from the same data as the pages.
// Every other page is converted from its HTML (lib/agent-markdown.ts). See worker.ts.
import { frontMatter, markdownPath } from '@rbee/client/markdown'
import { htmlFragmentToMarkdown } from '@/lib/agent-markdown'
import { type CatalogModel, KIND_LABEL, loadCatalog, modelHref } from '@/lib/catalog'
import { fetchCivitAIModels, loadCivitAIModel, mainFile } from '@/lib/civitai'
import { modelCommands, shellWord } from '@/lib/commands'
import { CIVITAI_URL, DOCS_URL } from '@/lib/constants'
import { formatBytes } from '@/lib/format'
import {
  GATED_NOTE,
  type GgufFiles,
  isSupported,
  memoryForGb,
  obstacleTo,
  otherVersionsHref,
  pickGgufFile,
  SUPPORTED_FAMILIES,
} from '@/lib/gguf'
import { fetchModels, type HuggingFaceModel, loadModelPage, modelsUrl } from '@/lib/huggingface'
import { readSearch, SORTS, writeSearch } from '@/lib/huggingface-search'
import * as pages from '@/lib/pages'
import { fitTitle, SITE } from '@/lib/seo'
import { BACKENDS, WORKERS, workerById } from '@/lib/workers'

export interface MarkdownPage {
  /** Canonical HTML URL of the page. */
  url: string
  /** With the front matter */
  markdown: string
  /** Whether something is missing that may be there a minute later */
  incomplete?: boolean
}

/** `query` is of the address of a list with a search. */
function toPage({ title, description, path }: pages.PageInfo, body: string[], query = ''): MarkdownPage {
  const url = `${SITE.url}${path}${query}`
  return {
    url,
    markdown: `${frontMatter({ title: fitTitle(title), description, url })}\n\n${body.join('\n').trim()}\n`,
  }
}

const cell = (s: string | number | undefined) =>
  String(s ?? '—')
    .replace(/\|/g, '\\|')
    .replace(/\s+/g, ' ')
const table = (header: string[], rows: (string | number | undefined)[][]) =>
  [
    `| ${header.join(' | ')} |`,
    `| ${header.map(() => '---').join(' | ')} |`,
    ...rows.map((r) => `| ${r.map(cell).join(' | ')} |`),
  ].join('\n')
const day = (date?: string) => date?.slice(0, 10)
const mdUrl = (path: string) => `${SITE.url}${markdownPath(path)}`

/** A README's headings move down two levels, under the page's `## Model card` / `## README`. */
function nestReadme(readme: string): string {
  const stripped = readme.replace(/^---\n[\s\S]*?\n---\n/, '') // HuggingFace model-card metadata
  let inFence = false
  return stripped
    .split('\n')
    .map((line) => {
      if (/^\s*(```|~~~)/.test(line)) inFence = !inFence
      const level = !inFence && line.match(/^(#{1,6}) /)?.[1]?.length
      return level ? `${'#'.repeat(Math.min(level + 2, 6))}${line.slice(level)}` : line
    })
    .join('\n')
    .trim()
}

// --- /models ----------------------------------------------------------------------------------

async function modelsPage(): Promise<MarkdownPage> {
  const { models, failed, incomplete } = await loadCatalog()
  const row = (m: CatalogModel) => [
    `[${m.name}](${mdUrl(modelHref(m.id))})`,
    m.org,
    KIND_LABEL[m.kind],
    m.size && `\`${shellWord(`${m.id}:${m.size.file}`)}\``,
    m.size && formatBytes(m.size.bytes),
    m.size && `${m.size.memoryGb} GB`,
    m.gated ? 'yes' : 'no',
  ]
  const page = toPage(pages.MODELS_PAGE, [
    '# Models',
    '',
    `Chat and code models in GGUF format, from HuggingFace. rbee stream runs ${SUPPORTED_FAMILIES}. Hand-picked models ` +
      'come first, then the most downloaded. Sizes are of the recommended file; each model page lists every file. ' +
      'A gated model asks you to accept its terms on HuggingFace first.',
    '',
    ...(failed ? ['> [!WARNING]\n> HuggingFace could not be reached, so models are missing.', ''] : []),
    table(['Model', 'By', 'Type', 'Recommended model and file', 'Download', 'Memory needed', 'Gated'], models.map(row)),
    '',
    '## Install a model',
    '',
    'Put a recommended model and file of the list in the place of `<model>`. Without `--hive`, this machine does the work.',
    '',
    '```bash',
    ...modelCommands('<model>'),
    '```',
    '',
    `More models: [all HuggingFace GGUF models](${mdUrl('/models/huggingface')}).`,
  ])
  return { ...page, incomplete }
}

// --- /models/huggingface and /models/civitai ---------------------------------------------------

async function huggingFaceListPage(params: URLSearchParams): Promise<MarkdownPage> {
  const search = readSearch(params)
  const words = search.search.trim()
  const { models } = await fetchModels(modelsUrl(search))
  const shown = models.filter((model) => !model.adult)
  return toPage(
    pages.HUGGINGFACE_PAGE,
    [
      words ? `# HuggingFace GGUF models matching "${words}"` : '# HuggingFace GGUF models',
      '',
      `Repositories with GGUF files, the format rbee installs. Sorted by: ${SORTS[search.sort].toLowerCase()}. ` +
        `rbee stream runs ${SUPPORTED_FAMILIES}. Search with \`${SITE.url}/models/huggingface.md?search=<words>\`.`,
      '',
      shown.length
        ? table(
            ['Model', 'Architecture', 'rbee stream runs it', 'Gated', 'Downloads'],
            shown.map((model) => [
              `[${model.id}](${mdUrl(modelHref(model.id))})`,
              model.architecture,
              model.architecture && (isSupported(model.architecture) ? 'yes' : 'no'),
              model.gated ? 'yes' : 'no',
              model.downloads.toLocaleString('en-US'),
            ]),
          )
        : 'No models found.',
    ],
    writeSearch(search),
  )
}

async function civitAIListPage(query: string): Promise<MarkdownPage> {
  const { models } = await fetchCivitAIModels({
    types: ['Checkpoint'],
    sort: 'Most Downloaded',
    ...(query && { query }),
  })
  const shown = models.filter((model) => !model.nsfw)
  return toPage(
    pages.CIVITAI_PAGE,
    [
      query ? `# CivitAI checkpoints matching "${query}"` : '# CivitAI checkpoints',
      '',
      'Stable Diffusion checkpoints, most downloaded first. rbee stream cannot run image models yet. ' +
        `Search with \`${SITE.url}/models/civitai.md?query=<words>\`.`,
      '',
      shown.length
        ? table(
            ['Model', 'By', 'Download', 'Downloads'],
            shown.map((model) => {
              const file = mainFile(model.modelVersions?.[0])
              return [
                `[${model.name}](${mdUrl(`/models/civitai/${model.id}`)})`,
                model.creator?.username,
                file && formatBytes(file.sizeKB * 1024),
                (model.stats?.downloadCount ?? 0).toLocaleString('en-US'),
              ]
            }),
          )
        : 'No models found.',
    ],
    query && `?query=${encodeURIComponent(query)}`,
  )
}

// --- /models/huggingface/<org>/<repo> -----------------------------------------------------------

function runSection(model: HuggingFaceModel, files: GgufFiles | null): string[] {
  const obstacle = obstacleTo(model.architecture, files)
  const pick = pickGgufFile(files?.whole ?? [])
  if (obstacle || !files || !pick) {
    const search = obstacle?.kind === 'no-gguf' || obstacle?.kind === 'split'
    return [
      obstacle?.message ?? '',
      ...(search ? ['', `Look for another version: ${SITE.url}${otherVersionsHref(model.id)}`] : []),
    ]
  }
  return [
    ...(model.gated ? [`${GATED_NOTE} Its terms: ${model.url}`, ''] : []),
    `Download the recommended file (${pick.quant ?? pick.path}, ${formatBytes(pick.size)}, needs about ${memoryForGb(pick)} GB of memory) and start a worker:`,
    '',
    '```bash',
    ...modelCommands(shellWord(`${model.id}:${pick.path}`)),
    '```',
    '',
    'Pick a smaller file if the GPU has less memory. Every file that rbee can load:',
    '',
    table(
      ['File', 'Quantization', 'Size', 'Memory needed'],
      files.whole.map((f) => [`\`${f.path}\``, f.quant ?? undefined, formatBytes(f.size), `${memoryForGb(f)} GB`]),
    ),
    '',
    ...(files.split.length ? [`Split into parts, which rbee does not load: ${files.split.join(', ')}.`, ''] : []),
    `Then call it through the queen's OpenAI-compatible API, with \`model: "${model.id}"\`. See the [OpenAI-compatible API docs](${DOCS_URL}/openai-api.md).`,
  ]
}

async function huggingFaceModelPage(slug: string): Promise<MarkdownPage | null> {
  const loaded = await loadModelPage(slug)
  if (!loaded) return null
  const { model, readme, files, incomplete } = loaded
  const page = toPage(pages.huggingFaceModelPage(model), [
    `# ${model.id}`,
    '',
    table(
      ['', ''],
      [
        ['Author', model.author],
        ['Downloads', model.downloads.toLocaleString('en-US')],
        ['Likes', model.likes.toLocaleString('en-US')],
        ['Task', model.task],
        ['Architecture', model.architecture],
        ['License', model.license],
        ['Gated', model.gated ? 'yes' : 'no'],
        ['Last modified', day(model.updatedAt)],
        ['On HuggingFace', model.url],
      ],
    ),
    '',
    '## Run it with rbee stream',
    '',
    ...runSection(model, files),
    ...(readme ? ['', '## Model card', '', nestReadme(readme)] : []),
  ])
  return { ...page, incomplete }
}

// --- /models/civitai/<id> -----------------------------------------------------------------------

async function civitAIModelPage(slug: string): Promise<MarkdownPage | null> {
  const model = await loadCivitAIModel(slug)
  if (!model) return null
  const info = pages.civitAIModelPage(model)
  const url = `${SITE.url}${info.path}`
  const versions = model.modelVersions ?? []
  const latest = versions[0]

  return toPage(info, [
    `# ${model.name}`,
    '',
    table(
      ['', ''],
      [
        ['Type', model.type],
        ['Base model', latest?.baseModel],
        ['By', model.creator?.username],
        ['Downloads', (model.stats?.downloadCount ?? 0).toLocaleString('en-US')],
        ['Commercial use', model.allowCommercialUse?.join(', ') || undefined],
        ['On CivitAI', `${CIVITAI_URL}/models/${model.id}`],
      ],
    ),
    '',
    'rbee stream cannot run image models yet.',
    '',
    '## Versions',
    '',
    ...versions.slice(0, 10).flatMap((v) => [
      `### ${v.name}${v.baseModel ? ` (${v.baseModel})` : ''}`,
      '',
      ...(v.trainedWords?.length ? [`Trigger words: ${v.trainedWords.map((w) => `\`${w}\``).join(', ')}`, ''] : []),
      table(
        ['File', 'Size', 'Download'],
        (v.files ?? []).map((f) => [
          `\`${f.name}\`${f.primary ? ' (primary)' : ''}`,
          formatBytes(f.sizeKB * 1024),
          f.downloadUrl,
        ]),
      ),
      '',
    ]),
    ...(versions.length > 10 ? [`And ${versions.length - 10} older versions on CivitAI.`, ''] : []),
    ...(model.description ? ['## Description', '', htmlFragmentToMarkdown(model.description, new URL(url))] : []),
  ])
}

// --- /workers ------------------------------------------------------------------------------------

function workersPage(): MarkdownPage {
  return toPage(pages.WORKERS_PAGE, [
    '# Workers',
    '',
    'A worker is a separate process that runs one model on one device. A hive downloads the build for the device by ' +
      'itself when you start a worker.',
    '',
    table(
      ['Worker', 'Backends', 'What it runs'],
      WORKERS.map((w) => [
        `[${w.name}](${mdUrl(`/workers/${w.id}`)})`,
        w.builds.map(({ backend }) => BACKENDS[backend].label).join(', '),
        w.description,
      ]),
    ),
  ])
}

function workerPage(id: string): MarkdownPage | null {
  const worker = workerById(id)
  if (!worker) return null
  return toPage(pages.workerPage(worker), [
    `# ${worker.name}`,
    '',
    worker.description,
    '',
    table(
      ['Backend', 'Platforms', 'Needs'],
      worker.builds.map((build) => [BACKENDS[build.backend].label, build.platforms, build.needs]),
    ),
    '',
    `Model formats: ${worker.formats.join(', ')}. License: ${worker.license}. Source: ${worker.source}`,
    '',
    '## Install',
    '',
    'A start of a worker does this too. For another machine, add `--hive <name>` after `worker`.',
    '',
    '```bash',
    ...worker.builds.map((build) => build.install),
    '```',
  ])
}

// --- routing -------------------------------------------------------------------------------------

/** Markdown for a page, or null when it has no hand-written Markdown (or doesn't exist). */
export async function renderMarkdownPage(url: URL): Promise<MarkdownPage | null> {
  const path = url.pathname.replace(/\/$/, '')
  if (path === '/models') return modelsPage()
  if (path === '/workers') return workersPage()
  if (path === '/models/huggingface') return huggingFaceListPage(url.searchParams)
  if (path === '/models/civitai') return civitAIListPage(url.searchParams.get('query')?.trim() ?? '')
  const slug = path.match(/^\/models\/(huggingface|civitai)\/(.+)$/)
  if (slug?.[1] === 'huggingface') {
    return huggingFaceModelPage(slug[2] ?? '')
  }
  if (slug) return civitAIModelPage(slug[2] ?? '')
  const worker = path.match(/^\/workers\/([^/]+)$/)
  if (worker?.[1]) return workerPage(worker[1])
  return null
}

// Markdown written for AI agents, for the pages whose HTML is mostly cards, filters and browser-only
// controls: the model catalog, model pages and worker pages. Built from the same data as the pages.
// Every other page is converted from its HTML (lib/agent-markdown.ts). See worker.ts.
import {
  fetchCivitAIModels,
  fetchGWCWorker,
  fetchGWCWorkerReadme,
  fetchGWCWorkers,
  fetchHuggingFaceModel,
  fetchHuggingFaceModelReadme,
  fetchHuggingFaceModels,
} from '@rbee/marketplace-core'
import { htmlFragmentToMarkdown } from '@/lib/agent-markdown'
import { type CatalogModel, fromCivitAI, fromHuggingFace, loadCatalog } from '@/lib/catalog'
import { fetchCivitAIModelRaw } from '@/lib/civitai'
import { fetchGgufFiles, type GgufFile, memoryForGb, pickGgufFile } from '@/lib/gguf'
import { SITE } from '@/lib/seo'

const DOCS = 'https://docs.rbee.stream'

export interface MarkdownPage {
  title: string
  description: string
  /** Canonical HTML URL of the page. */
  url: string
  body: string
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
const gb = (n?: number) => (n === undefined ? undefined : `${n} GB`)
const fileGb = (bytes: number) => `${(bytes / 1024 ** 3).toFixed(bytes < 10 * 1024 ** 3 ? 2 : 1)} GB`
const mdUrl = (path: string) => `${SITE.url}${path}.md`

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
  const { models, failed } = await loadCatalog()
  const row = (m: CatalogModel) => [
    `[${m.name}](${mdUrl(m.href)})`,
    m.org,
    m.kindLabel,
    m.format,
    gb(m.downloadGb),
    gb(m.memoryGb),
    m.installable ? 'yes' : 'not yet',
  ]
  return {
    title: 'Models · rbee stream',
    description: 'Chat, code and image models from HuggingFace and CivitAI that rbee stream can run on your own GPUs.',
    url: `${SITE.url}/models`,
    body: [
      '# Models',
      '',
      'Chat and code models (GGUF, from HuggingFace) and image models (from CivitAI). Hand-picked models come first, ' +
        'then the most downloaded. Sizes are estimates for the recommended quantization; each model page lists every file.',
      '',
      ...(failed.length
        ? [`> [!WARNING]\n> ${failed.join(' and ')} could not be reached, so its models are missing.`, '']
        : []),
      table(['Model', 'By', 'Type', 'Format', 'Download', 'Memory needed', 'rbee can install'], models.map(row)),
      '',
      '## Install a model',
      '',
      'rbee installs HuggingFace GGUF models. On a machine running `rbee-hive`:',
      '',
      '```bash',
      'rbee model --hive <hive> download <org>/<repo>',
      'rbee hive-jobs --hive <hive> worker-spawn --model <org>/<repo> --worker cuda  # or metal, cpu',
      '```',
      '',
      `More models: [all HuggingFace GGUF models](${mdUrl('/models/huggingface')}), [all CivitAI models](${mdUrl('/models/civitai')}).`,
    ].join('\n'),
  }
}

// --- /models/huggingface and /models/civitai ---------------------------------------------------

async function huggingFaceListPage(search: string): Promise<MarkdownPage> {
  const { items } = await fetchHuggingFaceModels({
    filter: 'gguf',
    pipeline_tag: 'text-generation',
    sort: 'downloads',
    direction: -1,
    limit: 50,
    ...(search ? { search } : {}),
  })
  const models = items.filter((m) => !m.nsfw).map(fromHuggingFace)
  return {
    title: 'HuggingFace models · rbee stream',
    description: 'GGUF chat and code models on HuggingFace that rbee stream can install, most downloaded first.',
    url: `${SITE.url}/models/huggingface${search ? `?search=${encodeURIComponent(search)}` : ''}`,
    body: [
      search ? `# HuggingFace GGUF models matching "${search}"` : '# HuggingFace GGUF models',
      '',
      'Text-generation models in GGUF format, the format rbee installs, most downloaded first. ' +
        `Search with \`${SITE.url}/models/huggingface.md?search=<words>\`. Sizes are estimates from the parameter count.`,
      '',
      models.length
        ? table(
            ['Model', 'By', 'Type', 'Download', 'Memory needed', 'Downloads'],
            models.map((m) => [
              `[${m.id}](${mdUrl(m.href)})`,
              m.org,
              m.kindLabel,
              gb(m.downloadGb),
              gb(m.memoryGb),
              m.downloads.toLocaleString('en-US'),
            ]),
          )
        : 'No models found.',
    ].join('\n'),
  }
}

async function civitAIListPage(query: string): Promise<MarkdownPage> {
  const { items } = await fetchCivitAIModels({
    types: ['Checkpoint'],
    sort: 'Most Downloaded',
    limit: 50,
    ...(query ? { query } : {}),
  })
  const models = items.filter((m) => !m.nsfw).map(fromCivitAI)
  return {
    title: 'CivitAI models · rbee stream',
    description: 'Stable Diffusion checkpoints from CivitAI for the rbee stream image worker.',
    url: `${SITE.url}/models/civitai${query ? `?query=${encodeURIComponent(query)}` : ''}`,
    body: [
      query ? `# CivitAI checkpoints matching "${query}"` : '# CivitAI checkpoints',
      '',
      'Stable Diffusion checkpoints for `sd-worker-rbee`, most downloaded first. rbee-hive cannot download CivitAI ' +
        `models yet; download them yourself. Search with \`${SITE.url}/models/civitai.md?query=<words>\`.`,
      '',
      models.length
        ? table(
            ['Model', 'By', 'Download', 'Memory needed', 'Downloads'],
            models.map((m) => [
              `[${m.name}](${mdUrl(m.href)})`,
              m.org,
              gb(m.downloadGb),
              gb(m.memoryGb),
              m.downloads.toLocaleString('en-US'),
            ]),
          )
        : 'No models found.',
    ].join('\n'),
  }
}

// --- /models/huggingface/<org>/<repo> -----------------------------------------------------------

async function huggingFaceModelPage(modelId: string): Promise<MarkdownPage | null> {
  const [model, readme, files] = await Promise.all([
    fetchHuggingFaceModel(modelId).catch(() => null),
    fetchHuggingFaceModelReadme(modelId).catch(() => null),
    fetchGgufFiles(modelId).catch((): GgufFile[] => []),
  ])
  if (!model) return null
  const repo = model.id.split('/').pop() ?? model.id
  const pick = pickGgufFile(files)

  const install = pick
    ? [
        '## Run it with rbee stream',
        '',
        `On a machine running \`rbee-hive\`, download the recommended file (${pick.quant ?? pick.path}, ${fileGb(pick.size)}, needs about ${memoryForGb(pick)} GB of GPU memory) and start a worker:`,
        '',
        '```bash',
        `rbee model --hive <hive> download ${model.id}:${pick.path}`,
        `rbee hive-jobs --hive <hive> worker-spawn --model ${model.id}:${pick.path} --worker cuda  # or metal, cpu`,
        '```',
        '',
        'Pick a smaller file if the GPU has less memory. Every GGUF file in the repository:',
        '',
        table(
          ['File', 'Quantization', 'Size', 'Memory needed'],
          files.map((f) => [`\`${f.path}\``, f.quant ?? '—', fileGb(f.size), `${memoryForGb(f)} GB`]),
        ),
        '',
        `Then call it through the queen's OpenAI-compatible API, with \`model: "${model.id}"\`. See the [OpenAI-compatible API docs](${DOCS}/reference/api-openai-compatible.md).`,
      ]
    : [
        '## Run it with rbee stream',
        '',
        'rbee installs models in GGUF format, and this repository has no GGUF files. ' +
          `Look for a GGUF version: ${SITE.url}/models/huggingface.md?search=${encodeURIComponent(`${repo} gguf`)}`,
      ]

  return {
    title: `Run ${repo} locally · rbee stream`,
    description: `${repo} by ${model.author}: GGUF files, memory needs and how to run it on your own GPU with rbee stream.`,
    url: `${SITE.url}/models/huggingface/${encodeURIComponent(model.id)}`,
    body: [
      `# ${model.id}`,
      '',
      table(
        ['', ''],
        [
          ['Author', model.author],
          ['Downloads', model.downloads.toLocaleString('en-US')],
          ['Likes', model.likes.toLocaleString('en-US')],
          ['Task', String(model.metadata?.pipeline_tag ?? '—')],
          ['License', model.license ?? (model.tags.find((t) => t.startsWith('license:'))?.slice(8) || '—')],
          ['Last modified', model.updatedAt.toISOString().slice(0, 10)],
          ['On HuggingFace', model.url],
        ],
      ),
      '',
      ...install,
      ...(readme ? ['', '## Model card', '', nestReadme(readme)] : []),
    ].join('\n'),
  }
}

// --- /models/civitai/<id> -----------------------------------------------------------------------

async function civitAIModelPage(id: number): Promise<MarkdownPage | null> {
  const model = await fetchCivitAIModelRaw(id).catch(() => null)
  if (!model) return null
  const url = `${SITE.url}/models/civitai/${model.id}`
  const versions = model.modelVersions ?? []
  const latest = versions[0]
  const sizeGb = (kb?: number) => (kb ? `${(kb / 1024 ** 2).toFixed(2)} GB` : '—')

  return {
    title: `${model.name}: image model · rbee stream`,
    description: `${model.name}, ${latest?.baseModel ? `a ${latest.baseModel}` : 'an'} image model from CivitAI, and how to run it with rbee stream.`,
    url,
    body: [
      `# ${model.name}`,
      '',
      table(
        ['', ''],
        [
          ['Type', model.type],
          ['Base model', latest?.baseModel ?? '—'],
          ['By', model.creator?.username ?? '—'],
          ['Downloads', (model.stats?.downloadCount ?? 0).toLocaleString('en-US')],
          ['Commercial use', [model.allowCommercialUse ?? []].flat().join(', ') || '—'],
          ['On CivitAI', `https://civitai.com/models/${model.id}`],
        ],
      ),
      '',
      '## Run it with rbee stream',
      '',
      'Image models run on `sd-worker-rbee`. rbee-hive cannot download CivitAI models yet: download the file below ' +
        `yourself. See the [SD worker](${mdUrl('/workers/sd-worker-rbee')}).`,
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
            sizeGb(f.sizeKB),
            f.downloadUrl,
          ]),
        ),
        '',
      ]),
      ...(versions.length > 10 ? [`And ${versions.length - 10} older versions on CivitAI.`, ''] : []),
      ...(model.description ? ['## Description', '', htmlFragmentToMarkdown(model.description, new URL(url))] : []),
    ].join('\n'),
  }
}

// --- /workers ------------------------------------------------------------------------------------

const AVAILABILITY: Record<string, string> = {
  release: 'available',
  beta: 'beta',
  alpha: 'alpha',
  'coming-soon': 'coming soon',
}

async function workersPage(): Promise<MarkdownPage> {
  const workers = await fetchGWCWorkers({ limit: 50 })
  return {
    title: 'Workers · rbee stream',
    description: 'Workers are the programs that run models on your machines, for CUDA, Metal, ROCm or CPU.',
    url: `${SITE.url}/workers`,
    body: [
      '# Workers',
      '',
      'A worker is a separate process that runs one model on one GPU. rbee-hive installs and starts them. ' +
        'Each worker comes in a build per backend.',
      '',
      table(
        ['Worker', 'Version', 'Status', 'Backends', 'What it runs'],
        workers.map((w) => [
          `[${w.name}](${mdUrl(`/workers/${encodeURIComponent(w.id)}`)})`,
          w.version,
          AVAILABILITY[w.availability ?? 'release'] ?? w.availability,
          [...new Set(w.variants.map((v) => v.backend))].join(', '),
          w.description.replace(/^COMING SOON:\s*/i, ''),
        ]),
      ),
      '',
      'Install one on a hive with `rbee worker --hive <hive> download <worker>-<backend>`, for example ' +
        '`rbee worker --hive gpu download llm-worker-rbee-cuda`.',
    ].join('\n'),
  }
}

async function workerPage(id: string): Promise<MarkdownPage | null> {
  const [worker, readme] = await Promise.all([
    fetchGWCWorker(id).catch(() => null),
    fetchGWCWorkerReadme(id).catch(() => null),
  ])
  if (!worker) return null
  const backends = worker.tags.filter((t) => ['cpu', 'cuda', 'metal', 'rocm'].includes(t))
  const platforms = worker.tags.filter((t) => ['linux', 'macos', 'windows'].includes(t))
  return {
    title: `${worker.name} · rbee stream`,
    description: worker.description || `${worker.name}, a worker that runs models on your own GPUs with rbee stream.`,
    url: `${SITE.url}/workers/${encodeURIComponent(id)}`,
    body: [
      `# ${worker.name}`,
      '',
      worker.description ?? '',
      '',
      table(
        ['', ''],
        [
          ['ID', `\`${worker.id}\``],
          ['Version', String(worker.metadata?.version ?? '—')],
          ['Backends', backends.join(', ') || 'cpu'],
          ['Platforms', platforms.join(', ') || '—'],
          ['Model formats', String(worker.metadata?.supportedFormats ?? '—')],
          ['License', worker.license ?? '—'],
          ['Source', worker.url],
        ],
      ),
      '',
      '## Install',
      '',
      '```bash',
      ...(backends.length ? backends : ['cpu']).map((b) => `rbee worker --hive <hive> download ${worker.id}-${b}`),
      '```',
      ...(readme ? ['', '## README', '', nestReadme(readme)] : []),
    ].join('\n'),
  }
}

// --- routing -------------------------------------------------------------------------------------

/** Markdown for a page, or null when it has no hand-written Markdown (or doesn't exist). */
export async function renderMarkdownPage(url: URL): Promise<MarkdownPage | null> {
  let path = url.pathname.replace(/\/$/, '')
  try {
    path = decodeURIComponent(path)
  } catch {
    // Already decoded, or a literal "%" in a model name.
  }
  if (path === '/models') return modelsPage()
  if (path === '/workers') return workersPage()
  if (path === '/models/huggingface') return huggingFaceListPage(url.searchParams.get('search')?.trim() ?? '')
  if (path === '/models/civitai') return civitAIListPage(url.searchParams.get('query')?.trim() ?? '')
  const hf = path.match(/^\/models\/huggingface\/(.+)$/)
  if (hf?.[1]) return huggingFaceModelPage(hf[1])
  const civitai = path.match(/^\/models\/civitai\/(\d+)/)
  if (civitai?.[1]) return civitAIModelPage(Number(civitai[1]))
  const worker = path.match(/^\/workers\/([^/]+)$/)
  if (worker?.[1]) return workerPage(worker[1])
  return null
}

export function pageToMarkdown(page: MarkdownPage): string {
  const yaml = (s: string) => JSON.stringify(s)
  return [
    '---',
    `title: ${yaml(page.title)}`,
    `description: ${yaml(page.description)}`,
    `url: ${page.url}`,
    '---',
    '',
    page.body.trim(),
    '',
  ].join('\n')
}

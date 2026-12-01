// rbee.stream/llms.txt: what this site is and where its pages are, for AI agents (https://llmstxt.org).
// Every page link points at the page's Markdown version; worker.ts serves those.
import { fetchGWCWorkers } from '@rbee/marketplace-core'
import { FEATURED_MODELS } from '@/lib/catalog'
import { SITE } from '@/lib/seo'

export const revalidate = 86400

const DOCS = 'https://docs.rbee.stream'
const md = (path: string) => `${SITE.url}${path === '/' ? '/index' : path}.md`

export async function GET() {
  const workers = await fetchGWCWorkers({ limit: 50 }).catch(() => [])
  const text = [
    `# ${SITE.name}`,
    '',
    `> ${SITE.description}`,
    '',
    'Every page on this site is also available as Markdown. Add `.md` to the URL (`https://rbee.stream/models.md`), ' +
      'add `.txt` to get the same Markdown as plain text, or request the normal URL with the header ' +
      '`Accept: text/markdown`. All three return the same content.',
    '',
    '## Pages',
    '',
    `- [Home](${md('/')}): what rbee stream is, how it works and how to install it`,
    `- [Models](${md('/models')}): chat, code and image models rbee stream can run, with download size and memory needed`,
    `- [HuggingFace GGUF models](${md('/models/huggingface')}): search with \`?search=<words>\``,
    `- [CivitAI checkpoints](${md('/models/civitai')}): Stable Diffusion models, search with \`?query=<words>\``,
    `- [Workers](${md('/workers')}): the programs that run models, per GPU backend`,
    `- [Connect a machine](${md('/connect')}): install rbee stream on a GPU machine and manage it from the browser`,
    '',
    '## Featured models',
    '',
    ...FEATURED_MODELS.map(
      (m) =>
        `- [${m.name}](${md(m.href)}): ${m.kindLabel.toLowerCase()} model by ${m.org}, about ${m.memoryGb} GB of memory`,
    ),
    '',
    ...(workers.length
      ? [
          '## Workers',
          '',
          ...workers.map((w) => `- [${w.name}](${md(`/workers/${encodeURIComponent(w.id)}`)}): ${w.description}`),
          '',
        ]
      : []),
    '## Documentation',
    '',
    `- [Docs index](${DOCS}/llms.txt): every documentation page, as Markdown`,
    `- [Installation](${DOCS}/getting-started/installation.md)`,
    `- [OpenAI-compatible API](${DOCS}/reference/api-openai-compatible.md)`,
    `- [CLI reference](${DOCS}/reference/cli.md)`,
    '',
    '## Optional',
    '',
    `- [All documentation in one file](${DOCS}/llms-full.txt)`,
    `- [Source code](https://github.com/rbee-stream/rbee)`,
    '',
  ].join('\n')

  return new Response(text, { headers: { 'content-type': 'text/plain; charset=utf-8' } })
}

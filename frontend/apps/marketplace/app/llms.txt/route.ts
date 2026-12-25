// rbee.stream/llms.txt: what this site is and where its pages are, for AI agents (https://llmstxt.org).
// Every page link points at the page's Markdown version; worker.ts serves those.
import { FEATURED_MODELS, modelHref } from '@/lib/catalog'
import { DOCS_URL, GITHUB_URL } from '@/lib/constants'
import { SUPPORTED_FAMILIES } from '@/lib/gguf'
import { SITE } from '@/lib/seo'
import { WORKERS } from '@/lib/workers'

export const revalidate = 86400

const md = (path: string) => `${SITE.url}${path === '/' ? '/index' : path}.md`

export async function GET() {
  const text = [
    `# ${SITE.name}`,
    '',
    `> ${SITE.description}`,
    '',
    'Every page on this site is also available as Markdown. Add `.md` to the URL ' +
      `(\`${md('/models')}\`), ` +
      'add `.txt` to get the same Markdown as plain text, or request the normal URL with the header ' +
      '`Accept: text/markdown`. All three return the same content.',
    '',
    '## Pages',
    '',
    `- [Home](${md('/')}): what rbee stream is, how it works and how to install it`,
    `- [Models](${md('/models')}): chat and code models rbee stream can run (${SUPPORTED_FAMILIES}), with download size and memory needed`,
    `- [HuggingFace GGUF models](${md('/models/huggingface')}): search with \`?search=<words>\``,
    `- [CivitAI checkpoints](${md('/models/civitai')}): image models, which rbee stream does not run; search with \`?query=<words>\``,
    `- [Workers](${md('/workers')}): the programs that run models, per GPU backend`,
    `- [Connect a machine](${md('/connect')}): install rbee stream on a GPU machine and manage it from the browser`,
    '',
    '## Featured models',
    '',
    ...FEATURED_MODELS.map((m) => `- [${m.name}](${md(modelHref(m.id))}): ${m.kind} model by ${m.org}`),
    '',
    '## Workers',
    '',
    ...WORKERS.map((w) => `- [${w.name}](${md(`/workers/${w.id}`)}): ${w.description}`),
    '',
    '## Documentation',
    '',
    `- [Docs index](${DOCS_URL}/llms.txt): every documentation page, as Markdown`,
    `- [Installation](${DOCS_URL}/getting-started/installation.md)`,
    `- [OpenAI-compatible API](${DOCS_URL}/reference/api-openai-compatible.md)`,
    `- [CLI reference](${DOCS_URL}/reference/cli.md)`,
    '',
    '## Optional',
    '',
    `- [All documentation in one file](${DOCS_URL}/llms-full.txt)`,
    `- [Source code](${GITHUB_URL})`,
    '',
  ].join('\n')

  return new Response(text, { headers: { 'content-type': 'text/plain; charset=utf-8' } })
}

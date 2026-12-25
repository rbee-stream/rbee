// Writes the Markdown versions of the docs to out/ after `next build`: <page>.md for every page, llms.txt and
// llms-full.txt. worker.ts serves them.
import { readFile, writeFile } from 'node:fs/promises'
import path from 'node:path'
import { fileURLToPath } from 'node:url'
import order from '../app/_meta.ts'

const ROOT = path.join(path.dirname(fileURLToPath(import.meta.url)), '..')
const SITE_URL = 'https://docs.rbee.stream'
const TITLE = 'rbee stream documentation'
const SUMMARY =
  'rbee stream runs language models on the machines you own and puts them behind one OpenAI-compatible API. Free and open source.'

/** What the pages of Nextra do not show, and links that work outside the site */
const forReaders = (source, name) =>
  source
    .replace(/<!--.*?-->\n/gs, '')
    .replaceAll('](#', `](/${name}#`)
    .replace(/\]\(\/([a-z-]*)(#[^)]*)?\)/g, (_, page, anchor = '') => `](${SITE_URL}/${page || 'index'}.md${anchor})`)

async function readPage(name) {
  const file = name === 'index' ? 'app/page.md' : `app/${name}/page.md`
  const body = forReaders(await readFile(path.join(ROOT, file), 'utf8'), name).trim()
  const [heading, description] = body.split('\n\n')
  const url = `${SITE_URL}/${name === 'index' ? '' : name}`
  const title = heading.replace('# ', '')
  return { name, title, description: description.replaceAll('\n', ' '), body, url }
}

const pages = await Promise.all(Object.keys(order).map(readPage))
const write = (file, text) => writeFile(path.join(ROOT, 'out', file), `${text.trim()}\n`)
const markdown = ({ title, url, body }) => `---\ntitle: ${JSON.stringify(title)}\nurl: ${url}\n---\n\n${body}`

for (const page of pages) await write(`${page.name}.md`, markdown(page))

await write(
  'llms.txt',
  `# ${TITLE}

> ${SUMMARY}

Every page is also available as Markdown. Add \`.md\` to its URL (\`${SITE_URL}/first-model.md\`), add \`.txt\` to get the same Markdown as plain text, or request the normal URL with the header \`Accept: text/markdown\`. All three return the same content.

## Pages

${pages.map((page) => `- [${page.title}](${SITE_URL}/${page.name}.md): ${page.description}`).join('\n')}

## Optional

- [All pages in one file](${SITE_URL}/llms-full.txt)
- [rbee.stream](https://rbee.stream/llms.txt): the website, with the models and workers`,
)
await write('llms-full.txt', `# ${TITLE}\n\n> ${SUMMARY}\n\n${pages.map(markdown).join('\n\n')}`)

console.log(`Markdown: ${pages.length} pages, llms.txt and llms-full.txt written to out/`)

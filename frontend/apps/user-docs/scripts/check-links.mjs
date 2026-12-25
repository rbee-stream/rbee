// Checks the exported site in out/: each link inside the docs, in the HTML and in the Markdown, leads to a file that is
// there, and to a heading that is on it.
import { readdir, readFile } from 'node:fs/promises'
import path from 'node:path'
import { fileURLToPath } from 'node:url'

const OUT = path.join(path.dirname(fileURLToPath(import.meta.url)), '../out')
const SITE_URL = 'https://docs.rbee.stream'

const entries = await readdir(OUT, { recursive: true, withFileTypes: true })
const all = entries
  .filter((entry) => entry.isFile())
  .map((entry) => path.relative(OUT, path.join(entry.parentPath, entry.name)))
const files = new Set(all)
const read = async (file) => [file, await readFile(path.join(OUT, file), 'utf8')]
const html = await Promise.all(all.filter((file) => file.endsWith('.html')).map(read))
const markdown = await Promise.all(all.filter((file) => file.endsWith('.md') || /^llms.*\.txt$/.test(file)).map(read))

const ids = new Map(html.map(([file, text]) => [file, new Set([...text.matchAll(/\sid="([^"]+)"/g)].map((m) => m[1]))]))
const pageOf = (file) => file.replace(/\.md$/, '.html')

/** What is wrong with a link in a file, or nothing. The site answers `/page` with page.html. */
function problem(link, from) {
  const url = new URL(link.replaceAll('&amp;', '&'), `${SITE_URL}/${from}`)
  if (url.origin !== SITE_URL) return
  const name = url.pathname.slice(1) || 'index.html'
  // The theme puts this on the page for an unknown address too, which has no such place.
  if (url.hash === '#nextra-skip-nav') return
  const file = [name, `${name}.html`].find((file) => files.has(file))
  if (!file) return 'no such page'
  const anchor = decodeURIComponent(url.hash.slice(1))
  if (anchor && !ids.get(pageOf(file))?.has(anchor)) return 'no such heading'
}

const links = [
  ...html.flatMap(([file, text]) => [...text.matchAll(/\s(?:href|src)="([^"]*)"/g)].map((m) => [file, m[1]])),
  ...markdown.flatMap(([file, text]) => [...text.matchAll(/\]\(([^)\s]+)\)/g)].map((m) => [file, m[1]])),
]
const broken = links.flatMap(([file, link]) => {
  const reason = problem(link, file)
  return reason ? [`${file}: ${link}: ${reason}`] : []
})
if (broken.length) {
  console.error([...new Set(broken)].join('\n'))
  process.exit(1)
}
console.log(`Links: ${links.length} in ${html.length} pages and ${markdown.length} Markdown files are good`)

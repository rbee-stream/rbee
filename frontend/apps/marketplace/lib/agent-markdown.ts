// Turns a rendered rbee.stream page into Markdown for AI agents (see worker.ts).
//
// Only <main> is converted: the nav and footer are the same on every page. Pages steer the output
// with data-md attributes (or the <ForAgents> / <ForHumans> components that set them):
//   data-md="skip"  dropped from the Markdown (visual-only or browser-only UI)
//   data-md="only"  kept in the Markdown even though the element is hidden on the site
// Elements hidden on the site (`hidden`, aria-hidden) are dropped unless they carry data-md="only".
import type { Element, Nodes as HastNodes, Root as HastRoot } from 'hast'
import { fromHtml } from 'hast-util-from-html'
import { toMdast } from 'hast-util-to-mdast'
import type { Root as MdastRoot } from 'mdast'
import { gfmToMarkdown } from 'mdast-util-gfm'
import { toMarkdown } from 'mdast-util-to-markdown'
import { SKIP, visit } from 'unist-util-visit'

const DROP_TAGS = new Set([
  'script',
  'style',
  'noscript',
  'template',
  'svg',
  'canvas',
  'iframe',
  'button',
  'input',
  'select',
  'textarea',
  'nav',
])

/** Hosts whose pages are also served as Markdown at `<path>.md`. */
const MARKDOWN_HOSTS = new Set(['rbee.stream', 'docs.rbee.stream'])
/** rbee.stream paths that aren't pages (redirects to files). */
const NOT_PAGES = new Set(['/install'])

function find(node: HastNodes, test: (el: Element) => boolean): Element | undefined {
  if (node.type === 'element' && test(node)) return node
  if ('children' in node) {
    for (const child of node.children) {
      const hit = find(child as HastNodes, test)
      if (hit) return hit
    }
  }
  return undefined
}

function textOf(node: HastNodes): string {
  if (node.type === 'text') return node.value
  if ('children' in node) return node.children.map((c) => textOf(c as HastNodes)).join('')
  return ''
}

/** The Markdown URL of a page, for links an agent will follow. Other links stay as they are. */
export function markdownUrl(href: string, base: URL): string {
  let url: URL
  try {
    url = new URL(href, base)
  } catch {
    return href
  }
  if (url.protocol !== 'https:' && url.protocol !== 'http:') return href
  const sameSite = url.host === base.host || MARKDOWN_HOSTS.has(url.hostname)
  const isPage = !/\.[a-z0-9]+$/i.test(url.pathname) && !NOT_PAGES.has(url.pathname)
  if (sameSite && isPage) {
    const path = url.pathname.replace(/\/$/, '')
    url.pathname = `${path || '/index'}.md`
  }
  return url.href
}

const BLOCK_TAGS = new Set([
  'h1',
  'h2',
  'h3',
  'h4',
  'h5',
  'h6',
  'p',
  'div',
  'ul',
  'ol',
  'li',
  'section',
  'article',
  'pre',
])
const INLINE_TAGS = new Set(['span', 'a', 'code', 'strong', 'em', 'b', 'i', 'small', 'abbr', 'time'])
const isHeading = (el: Element) => /^h[1-6]$/.test(el.tagName)
const h = (tagName: string, properties: Element['properties'], children: Element['children']): Element => ({
  type: 'element',
  tagName,
  properties,
  children,
})

/**
 * A card that is one big link (<a> around a heading, text and a call to action) becomes the heading
 * as a link plus the card's text. Without a heading, the card's pieces become one link line.
 */
function unwrapCardLink(a: Element): Element | undefined {
  const blocks = a.children.filter((c): c is Element => c.type === 'element' && BLOCK_TAGS.has(c.tagName))
  if (blocks.length === 0 && !find(a, (e) => e !== a && BLOCK_TAGS.has(e.tagName))) return undefined
  const href = a.properties.href
  const heading = find(a, (e) => isHeading(e))
  if (heading) {
    heading.children = [h('a', { href }, heading.children)]
    // Links inside the card point to the same place; keep their text only.
    visit(a, 'element', (inner) => {
      if (inner !== heading.children[0] && inner.tagName === 'a') inner.tagName = 'span'
    })
    return h('div', {}, a.children)
  }
  const parts: string[] = []
  visit(a, 'text', (t) => {
    const s = t.value.trim()
    if (s) parts.push(s)
  })
  return h('p', {}, [h('a', { href }, [{ type: 'text', value: parts.join(' · ') }])])
}

function clean(main: Element) {
  // React's markers between adjacent text pieces.
  visit(main, 'comment', (_node, index, parent) => {
    parent?.children.splice(index as number, 1)
    return [SKIP, index as number]
  })

  visit(main, 'element', (el, index, parent) => {
    const md = el.properties.dataMd
    const hidden = el.properties.hidden != null && el.properties.hidden !== false
    const ariaHidden = String(el.properties.ariaHidden) === 'true'
    if (md === 'only') {
      delete el.properties.hidden
      delete el.properties.ariaHidden
      return
    }
    if (md === 'skip' || hidden || ariaHidden || DROP_TAGS.has(el.tagName)) {
      parent?.children.splice(index as number, 1)
      return [SKIP, index as number]
    }
    // Images are decoration here: cover art and thumbnails.
    if (el.tagName === 'img' || el.tagName === 'picture') {
      parent?.children.splice(index as number, 1)
      return [SKIP, index as number]
    }
    if (el.tagName === 'a') {
      // Heading permalinks ("#") mean nothing out of the page.
      if (textOf(el).trim() === '#') {
        parent?.children.splice(index as number, 1)
        return [SKIP, index as number]
      }
      const replacement = unwrapCardLink(el)
      if (!replacement) return
      parent?.children.splice(index as number, 1, replacement)
      return [SKIP, index as number]
    }
    if (el.tagName === 'pre') return SKIP
    // Badges and labels laid out side by side by CSS have no space between them in the HTML.
    const elements = el.children.filter((c) => c.type === 'element')
    const onlyInline =
      elements.length > 1 &&
      elements.every((c) => INLINE_TAGS.has((c as Element).tagName)) &&
      el.children.every((c) => c.type === 'element' || (c.type === 'text' && !c.value.trim()))
    if (onlyInline) {
      el.children = elements.flatMap((c, i) => (i === 0 ? [c] : [{ type: 'text' as const, value: ' ' }, c]))
    }
  })
}

function elementToMarkdown(root: Element, base: URL): string {
  clean(root)
  const tree = toMdast(root) as MdastRoot
  visit(tree, ['link', 'definition', 'image'], (node) => {
    if ('url' in node) node.url = node.type === 'image' ? new URL(node.url, base).href : markdownUrl(node.url, base)
  })
  return toMarkdown(tree, {
    extensions: [gfmToMarkdown()],
    bullet: '-',
    emphasis: '_',
    fence: '`',
    fences: true,
    rule: '-',
    listItemIndent: 'one',
  }).trim()
}

/** Markdown for a piece of HTML, such as a model description from an API. */
export function htmlFragmentToMarkdown(html: string, base: URL): string {
  const root = fromHtml(html, { fragment: true })
  return elementToMarkdown(h('div', {}, root.children as Element['children']), base)
}

export interface PageMarkdown {
  title: string
  description: string
  url: string
  markdown: string
}

export function htmlToMarkdown(html: string, pageUrl: URL): PageMarkdown {
  const doc = fromHtml(html) as HastRoot
  const titleEl = find(doc, (el) => el.tagName === 'title')
  const descEl = find(doc, (el) => el.tagName === 'meta' && el.properties.name === 'description')
  const canonicalEl = find(
    doc,
    (el) => el.tagName === 'link' && Array.isArray(el.properties.rel) && el.properties.rel.includes('canonical'),
  )
  const main = find(doc, (el) => el.tagName === 'main') ?? find(doc, (el) => el.tagName === 'body')

  const title = titleEl ? textOf(titleEl).trim() : ''
  const description = String(descEl?.properties.content ?? '').trim()
  const url = String(canonicalEl?.properties.href ?? pageUrl.href)

  const body = main ? elementToMarkdown(main, pageUrl) : ''

  const yaml = (s: string) => JSON.stringify(s)
  const frontmatter = [
    '---',
    `title: ${yaml(title)}`,
    ...(description ? [`description: ${yaml(description)}`] : []),
    `url: ${url}`,
    '---',
  ].join('\n')

  return { title, description, url, markdown: `${frontmatter}\n\n${body}\n` }
}

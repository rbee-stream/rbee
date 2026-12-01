#!/usr/bin/env node
// Renders every docs page to Markdown for AI agents, next to the static HTML export.
//
//   out/<route>.md     one file per page (out/index.md for the landing page)
//   out/llms.txt       index of all pages, in sidebar order (https://llmstxt.org)
//   out/llms-full.txt  every page in one file
//
// worker.ts serves these for `<page>.md`, `<page>.txt` (as text/plain) and `Accept: text/markdown`.
// The docs' JSX components have no Markdown form, so each one is rewritten below into the
// Markdown an agent should read. A component that is not handled stops the build, so a new one
// can't quietly reach agents as raw JSX.

import { mkdir, readdir, readFile, stat, writeFile } from 'node:fs/promises'
import path from 'node:path'
import { fileURLToPath, pathToFileURL } from 'node:url'
import remarkGfm from 'remark-gfm'
import remarkMdx from 'remark-mdx'
import remarkParse from 'remark-parse'
import remarkStringify from 'remark-stringify'
import { unified } from 'unified'
import { SKIP, visit } from 'unist-util-visit'

const ROOT = path.dirname(path.dirname(fileURLToPath(import.meta.url)))
const APP_DIR = path.join(ROOT, 'app')
const OUT_DIR = path.join(ROOT, 'out')
const SITE_URL = (process.env.NEXT_PUBLIC_SITE_URL || 'https://docs.rbee.stream').replace(/\/$/, '')
const SITE_TITLE = 'rbee stream Documentation'
const SITE_SUMMARY =
  'rbee stream is a self-hosted AI orchestration system that turns every GPU you own into one OpenAI-compatible AI cloud. ' +
  'These docs cover installing, configuring and operating it, from a single machine to a multi-machine fleet.'

// ---------------------------------------------------------------------------------------------
// Pages, in sidebar order
// ---------------------------------------------------------------------------------------------

async function readMeta(dir) {
  try {
    const mod = await import(pathToFileURL(path.join(dir, '_meta.ts')).href)
    return mod.default ?? {}
  } catch (err) {
    if (err.code === 'ERR_MODULE_NOT_FOUND') return {}
    throw err
  }
}

async function exists(p) {
  try {
    await stat(p)
    return true
  } catch {
    return false
  }
}

// Walks app/ the way Nextra builds the sidebar: entries named in _meta.ts first, in that order,
// then the rest alphabetically. Hidden entries and `_private` folders are skipped.
async function collectPages(dir = APP_DIR, route = '', section = null) {
  const meta = await readMeta(dir)
  const pages = []

  if (await exists(path.join(dir, 'page.mdx'))) {
    pages.push({ route: route || '/', file: path.join(dir, 'page.mdx'), section })
  }

  const entries = await readdir(dir, { withFileTypes: true })
  const children = entries
    .filter((e) => e.isDirectory() && !e.name.startsWith('_') && !e.name.startsWith('.'))
    .map((e) => e.name)
  const listed = Object.keys(meta).filter((k) => children.includes(k))
  const ordered = [...listed, ...children.filter((c) => !listed.includes(c)).sort()]

  for (const name of ordered) {
    const entry = meta[name]
    if (entry && typeof entry === 'object' && entry.display === 'hidden') continue
    const label = typeof entry === 'string' ? entry : (entry?.title ?? null)
    pages.push(
      ...(await collectPages(path.join(dir, name), `${route}/${name}`, section ?? { name, label: label ?? name })),
    )
  }
  return pages
}

// ---------------------------------------------------------------------------------------------
// JSX props: literal values only (strings, numbers, arrays, objects, plain template strings)
// ---------------------------------------------------------------------------------------------

// The MDX parser strips the JSX element's indentation from every line of a template string, which
// halves the indentation of code samples. Read the text from the source file instead.
let currentSource = ''
function templateText(quasi) {
  if (typeof quasi.start !== 'number') return quasi.value.cooked
  return currentSource.slice(quasi.start, quasi.end).replace(/\\([`$\\])/g, '$1')
}

function evalLiteral(node, where) {
  switch (node?.type) {
    case 'Literal':
      return node.value
    case 'TemplateLiteral':
      if (node.expressions.length > 0) throw new Error(`${where}: template string with \${} is not supported`)
      return node.quasis.map(templateText).join('')
    case 'ArrayExpression':
      return node.elements.map((el) => evalLiteral(el, where))
    case 'ObjectExpression':
      return Object.fromEntries(
        node.properties.map((p) => {
          if (p.type !== 'Property' || p.computed)
            throw new Error(`${where}: only plain object properties are supported`)
          const key = p.key.type === 'Identifier' ? p.key.name : p.key.value
          return [key, evalLiteral(p.value, where)]
        }),
      )
    case 'UnaryExpression':
      if (node.operator === '-') return -evalLiteral(node.argument, where)
      break
  }
  throw new Error(`${where}: unsupported expression (${node?.type})`)
}

function expressionValue(estree, where) {
  const stmt = estree?.body?.[0]
  if (!stmt) return undefined
  if (stmt.type !== 'ExpressionStatement') throw new Error(`${where}: expected an expression`)
  return evalLiteral(stmt.expression, where)
}

function props(node, where) {
  const out = {}
  for (const attr of node.attributes) {
    if (attr.type !== 'mdxJsxAttribute') throw new Error(`${where}: spread props are not supported`)
    if (attr.value === null || attr.value === undefined) out[attr.name] = true
    else if (typeof attr.value === 'string') out[attr.name] = attr.value
    else out[attr.name] = expressionValue(attr.value.data?.estree, `${where} ${attr.name}`)
  }
  return out
}

// ---------------------------------------------------------------------------------------------
// mdast builders
// ---------------------------------------------------------------------------------------------

const text = (value) => ({ type: 'text', value })
const strong = (value) => ({ type: 'strong', children: [text(value)] })
const paragraph = (...children) => ({ type: 'paragraph', children })
const code = (value, lang, meta) => ({
  type: 'code',
  lang: lang || null,
  meta: meta || null,
  value: value.replace(/\n+$/, ''),
})
const cell = (children) => ({ type: 'tableCell', children })
const inlineCode = (value) => ({ type: 'inlineCode', value })

function plainText(node) {
  if (node.type === 'text' || node.type === 'inlineCode') return node.value
  if (node.type === 'mdxTextExpression' || node.type === 'mdxFlowExpression') {
    const v = expressionValue(node.data?.estree, 'expression')
    return typeof v === 'string' ? v : ''
  }
  return (node.children ?? []).map(plainText).join('')
}

const blockTypes = new Set(['paragraph', 'heading', 'code', 'list', 'blockquote', 'table', 'thematicBreak', 'html'])

// Paragraph-wrap stray inline nodes so a component's children can sit at block level.
function asBlocks(children) {
  const blocks = []
  let run = []
  const flush = () => {
    if (run.some((n) => n.type !== 'text' || n.value.trim())) blocks.push(paragraph(...run))
    run = []
  }
  for (const child of children) {
    if (blockTypes.has(child.type) || child.type === 'mdxJsxFlowElement') {
      flush()
      blocks.push(child)
    } else run.push(child)
  }
  flush()
  return blocks
}

function codeFromChildren(node, where) {
  // <TerminalWindow>{`...`}</TerminalWindow>: one template-string expression, or plain text/code.
  const [only] = node.children.filter((c) => !(c.type === 'text' && !c.value.trim()))
  if (!only) return ''
  if (only.type === 'mdxFlowExpression' || only.type === 'mdxTextExpression')
    return expressionValue(only.data?.estree, where) ?? ''
  if (only.type === 'code') return only.value
  return plainText(node)
}

// ---------------------------------------------------------------------------------------------
// Component → Markdown
// ---------------------------------------------------------------------------------------------

const CALLOUT_KIND = { info: 'NOTE', warning: 'WARNING', error: 'CAUTION', success: 'TIP' }

// Each handler returns the mdast nodes that replace the element. `ctx.depth` is the level of the
// nearest heading above it, so accordion items can nest under it.
const components = {
  // Visual only.
  Separator: () => [],
  ForHumans: () => [],

  // Guidance written for agents; hidden on the website.
  ForAgents: (node) => asBlocks(node.children),

  // GitHub-style alert: > [!WARNING] / **Title** / body
  Callout: (node, p) => {
    const kind = CALLOUT_KIND[p.variant ?? 'info']
    if (!kind) throw new Error(`Callout: unknown variant "${p.variant}"`)
    // `html` prints as is: as text, the marker's brackets would be escaped.
    const head = { type: 'html', value: `[!${kind}]${p.title ? `\n**${p.title}**` : ''}` }
    return [{ type: 'blockquote', children: [head, ...asBlocks(node.children)] }]
  },

  CodeBlock: (node, p) => [
    code(p.code ?? codeFromChildren(node, 'CodeBlock'), p.language, p.title && `title="${p.title}"`),
  ],
  CodeSnippet: (node, p) => [code(p.code ?? codeFromChildren(node, 'CodeSnippet'), p.language)],
  TerminalWindow: (node, p) => [
    code(codeFromChildren(node, 'TerminalWindow'), p.language ?? 'text', p.title && `title="${p.title}"`),
  ],

  // Tabs on the site; every tab in turn for agents.
  CodeTabs: (_node, p) =>
    p.tabs.flatMap((tab) => [
      paragraph(strong(tab.label)),
      code(tab.code, tab.language, tab.title && `title="${tab.title}"`),
    ]),

  APIParameterTable: (_node, p) => {
    const header = ['Parameter', 'Type', 'Required', 'Default', 'Description']
    const rows = p.parameters.map((param) => [
      [inlineCode(param.name)],
      [inlineCode(param.type)],
      [text(param.required ? 'yes' : 'no')],
      param.default ? [inlineCode(param.default)] : [text('—')],
      [text(param.description)],
    ])
    return [
      {
        type: 'table',
        align: [],
        children: [header.map((h) => [text(h)]), ...rows].map((cells) => ({
          type: 'tableRow',
          children: cells.map(cell),
        })),
      },
    ]
  },

  // Cards of links → a bulleted list of links with their descriptions.
  CardGrid: (node, _p, ctx) => {
    const cards = node.children.filter((c) => c.type === 'mdxJsxFlowElement')
    if (cards.every((c) => c.name === 'LinkCard')) return [linkList(cards, ctx)]
    return asBlocks(node.children)
  },
  LinkCard: (node, _p, ctx) => [linkList([node], ctx)],

  // Collapsed sections on the site; expanded for agents, each item under its own heading.
  Accordion: (node) => asBlocks(node.children),
  AccordionItem: (node, _p, ctx) => {
    // A one-line <AccordionTrigger> is parsed as inline JSX inside a paragraph.
    const trigger = findJsx(node, 'AccordionTrigger')
    const content = findJsx(node, 'AccordionContent')
    const depth = Math.min((ctx.depth ?? 2) + 1, 6)
    return [
      { type: 'heading', depth, data: { generated: true }, children: [text(trigger ? plainText(trigger).trim() : '')] },
      ...(content ? asBlocks(content.children) : []),
    ]
  },

  // Generic UI pieces: keep their text.
  Badge: (node) => [text(plainText(node))],
  Button: (node) => [text(plainText(node))],
  Card: (node) => asBlocks(node.children),
  CardHeader: (node) => asBlocks(node.children),
  CardContent: (node) => asBlocks(node.children),
  CardFooter: (node) => asBlocks(node.children),
  CardTitle: (node) => [paragraph(strong(plainText(node)))],
  CardDescription: (node) => [paragraph(text(plainText(node)))],
}

function findJsx(node, name) {
  for (const child of node.children ?? []) {
    if (child.name === name) return child
    const hit = findJsx(child, name)
    if (hit) return hit
  }
  return undefined
}

function linkList(cards, ctx) {
  return {
    type: 'list',
    ordered: false,
    spread: false,
    children: cards.map((card) => {
      const p = props(card, 'LinkCard')
      const link = { type: 'link', url: ctx.rewriteUrl(p.href), children: [text(p.title)] }
      return {
        type: 'listItem',
        spread: false,
        children: [paragraph(link, ...(p.description ? [text(`: ${p.description}`)] : []))],
      }
    }),
  }
}

// Links to other pages point at their Markdown, as absolute URLs so they work out of context.
function rewriteUrl(url) {
  if (!url || !url.startsWith('/') || url.startsWith('//')) return url
  const [pathAndQuery, hash] = url.split('#')
  const pathname = pathAndQuery.split('?')[0].replace(/\/$/, '')
  if (path.extname(pathname)) return SITE_URL + url
  return `${SITE_URL}${pathname || '/index'}.md${hash ? `#${hash}` : ''}`
}

function transform(tree, file) {
  const ctx = { rewriteUrl, depth: 1 }

  // Repeat until no JSX is left: a handler's output can contain more components.
  for (let pass = 0; pass < 10; pass++) {
    let changed = false
    let depth = 1
    visit(tree, (node, index, parent) => {
      // Headings this script adds don't count: items of one accordion share a level.
      if (node.type === 'heading' && !node.data?.generated) depth = node.depth
      if (node.type === 'mdxjsEsm') {
        parent.children.splice(index, 1)
        changed = true
        return [SKIP, index]
      }
      if (node.type === 'mdxFlowExpression' || node.type === 'mdxTextExpression') {
        const v = expressionValue(node.data?.estree, `${file}: {expression}`)
        parent.children.splice(index, 1, ...(typeof v === 'string' && v ? [text(v)] : []))
        changed = true
        return [SKIP, index]
      }
      if (node.type !== 'mdxJsxFlowElement' && node.type !== 'mdxJsxTextElement') return
      const handler = components[node.name]
      if (!handler) {
        const line = node.position?.start.line
        throw new Error(
          `${file}:${line}: no Markdown rendering for <${node.name}>; add one in scripts/build-markdown.mjs`,
        )
      }
      const where = `${file}:${node.position?.start.line} <${node.name}>`
      let replacement = handler(node, props(node, where), { ...ctx, depth })
      if (parent.type === 'paragraph' || node.type === 'mdxJsxTextElement') {
        replacement = replacement.flatMap((n) => (n.type === 'paragraph' ? n.children : [n]))
      }
      parent.children.splice(index, 1, ...replacement)
      changed = true
      return [SKIP, index]
    })
    if (!changed) break
  }

  visit(tree, ['link', 'definition'], (node) => {
    node.url = rewriteUrl(node.url)
  })

  // Block-level nodes that ended up inside a paragraph (a component used inline) move out.
  visit(tree, 'paragraph', (node, index, parent) => {
    if (!node.children.some((c) => blockTypes.has(c.type))) return
    parent.children.splice(index, 1, ...asBlocks(node.children))
    return [SKIP, index]
  })
}

// ---------------------------------------------------------------------------------------------
// Rendering
// ---------------------------------------------------------------------------------------------

const parser = unified().use(remarkParse).use(remarkMdx).use(remarkGfm)
const printer = unified()
  .use(remarkGfm)
  .use(remarkStringify, { bullet: '-', emphasis: '_', fence: '`', fences: true, rule: '-', listItemIndent: 'one' })

function firstHeading(tree) {
  const h = tree.children.find((n) => n.type === 'heading' && n.depth === 1)
  return h ? plainText(h).trim() : null
}

function firstParagraph(tree) {
  const p = tree.children.find((n) => n.type === 'paragraph')
  if (!p) return ''
  const s = plainText(p).replace(/\s+/g, ' ').trim()
  return s.length > 200 ? `${s.slice(0, 197).replace(/\s+\S*$/, '')}…` : s
}

const yamlString = (s) => JSON.stringify(s)

async function renderPage(page) {
  const rel = path.relative(ROOT, page.file)
  const source = await readFile(page.file, 'utf8')
  currentSource = source
  const tree = parser.parse(source)
  transform(tree, rel)

  const title = firstHeading(tree) ?? page.route
  const description = firstParagraph(tree)
  const htmlUrl = SITE_URL + (page.route === '/' ? '/' : page.route)
  const body = printer.stringify(tree).trim()
  const frontmatter = [
    '---',
    `title: ${yamlString(title)}`,
    ...(description ? [`description: ${yamlString(description)}`] : []),
    `url: ${htmlUrl}`,
    '---',
  ].join('\n')

  const mdRoute = page.route === '/' ? '/index' : page.route
  return {
    ...page,
    title,
    description,
    htmlUrl,
    mdUrl: `${SITE_URL}${mdRoute}.md`,
    mdRoute,
    body,
    markdown: `${frontmatter}\n\n${body}\n`,
  }
}

async function main() {
  if (!(await exists(OUT_DIR))) throw new Error('out/ not found: run `next build` first')

  const pages = await Promise.all((await collectPages()).map(renderPage))

  for (const page of pages) {
    const target = path.join(OUT_DIR, `${page.mdRoute}.md`)
    await mkdir(path.dirname(target), { recursive: true })
    await writeFile(target, page.markdown)
  }

  // llms.txt: a heading per sidebar section, one link per page.
  const sections = new Map()
  for (const page of pages) {
    const label = page.section?.label ?? 'Overview'
    if (!sections.has(label)) sections.set(label, [])
    sections.get(label).push(page)
  }
  const llms = [
    `# ${SITE_TITLE}`,
    '',
    `> ${SITE_SUMMARY}`,
    '',
    'Every page is also available as Markdown. Add `.md` to its URL (`' +
      SITE_URL +
      '/getting-started/installation.md`), ' +
      'add `.txt` to get the same Markdown as plain text, or request the normal URL with the header ' +
      '`Accept: text/markdown`. All three return the same content. ' +
      `All pages in one file: ${SITE_URL}/llms-full.txt`,
    '',
    ...[...sections].flatMap(([label, list]) => [
      `## ${label}`,
      '',
      ...list.map((p) => `- [${p.title}](${p.mdUrl})${p.description ? `: ${p.description}` : ''}`),
      '',
    ]),
    '## Optional',
    '',
    `- [All pages in one file](${SITE_URL}/llms-full.txt)`,
    '- [rbee.stream](https://rbee.stream/llms.txt): the website, with the model and worker catalogs',
    '',
  ].join('\n')
  await writeFile(path.join(OUT_DIR, 'llms.txt'), llms)

  const full = [`# ${SITE_TITLE}`, '', `> ${SITE_SUMMARY}`, '', ...pages.map((p) => `${p.markdown.trim()}\n`)].join(
    '\n',
  )
  await writeFile(path.join(OUT_DIR, 'llms-full.txt'), full)

  console.log(`Markdown: ${pages.length} pages, llms.txt and llms-full.txt written to out/`)
}

main().catch((err) => {
  console.error(err.message)
  process.exit(1)
})

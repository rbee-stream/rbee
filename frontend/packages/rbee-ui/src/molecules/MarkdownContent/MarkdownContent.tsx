// Someone else's Markdown, such as a README, or HTML such as a model description, in the look of our own pages

'use client'

import type { Element, Root } from 'hast'
import type { Components, UrlTransform } from 'react-markdown'
import ReactMarkdown, { defaultUrlTransform } from 'react-markdown'
import rehypeRaw from 'rehype-raw'
import rehypeSanitize, { defaultSchema } from 'rehype-sanitize'
import rehypeSlug from 'rehype-slug'
import remarkGfm from 'remark-gfm'
import { EXIT, visit } from 'unist-util-visit'
import { BlogHeading } from '../BlogHeading'
import { CodeBlock } from '../CodeBlock'

export interface MarkdownContentProps {
  /** Markdown, which may have HTML in it or be all HTML */
  content: string
  /**
   * Where the content came from, e.g. `https://huggingface.co/<id>/blob/main/`. Relative links
   * resolve against it; without it they would resolve against our own page and 404.
   */
  linkBase?: string
  /** Base for relative image sources (e.g. HuggingFace's `/resolve/main/`). Defaults to linkBase. */
  imageBase?: string
}

/** Resolves a link from someone else's README or description against the place it came from. */
export function resolveContentUrl(url: string, base: string | undefined): string {
  const value = url.trim()
  if (!value || value.startsWith('#')) return value
  // "www.example.com" written without a scheme is meant as an outside link, not a relative path.
  if (/^www\.[^/\s]+\.[a-z]{2,}/i.test(value)) return `https://${value}`
  if (/^[a-z][a-z0-9+.-]*:/i.test(value) || value.startsWith('//')) return value
  if (!base) return value
  try {
    return new URL(value, base).href
  } catch {
    return value
  }
}

/** GitHub's rules, but a dropped <style> takes its CSS along instead of leaving it as page text. */
const SANITIZE_SCHEMA = { ...defaultSchema, strip: [...(defaultSchema.strip ?? []), 'style'] }

/**
 * The sanitizer prefixes ids, so links to them get the prefix too. `replaced` are the tags whose
 * component drops the author's id. A heading without one has the id of its text, without prefix.
 */
function rehypeFollowIds(replaced: string[]) {
  return (tree: Root) => {
    const ids = new Set<unknown>()
    visit(tree, 'element', (el) => {
      if (!replaced.includes(el.tagName)) ids.add(el.properties.id)
    })
    visit(tree, 'element', (el) => {
      const { href } = el.properties
      if (typeof href !== 'string' || !href.startsWith('#')) return
      const id = `user-content-${href.slice(1)}`
      if (ids.has(id)) el.properties.href = `#${id}`
    })
  }
}

/** Resolves each address in a srcset, such as `dark.png 1x, dark@2x.png 2x`, which react-markdown leaves alone. */
function rehypeSrcSet(base: string | undefined) {
  return (tree: Root) => {
    visit(tree, 'element', ({ properties }) => {
      if (typeof properties.srcSet !== 'string') return
      properties.srcSet = properties.srcSet.replace(
        /([^\s,](?:\S*[^\s,])?)(\s+[^\s,][^,]*)?/g,
        (_, url: string, size = '') => resolveContentUrl(url, base) + size,
      )
    })
  }
}

/** Alt text for an image the author gave none: its file name, as words. */
function altFromSrc(src: unknown): string {
  if (typeof src !== 'string') return 'Image'
  let name = src.split(/[?#]/)[0]?.split('/').pop() ?? ''
  try {
    name = decodeURIComponent(name)
  } catch {
    // A % that encodes nothing is a part of the name.
  }
  const words = name
    .replace(/\.[a-z0-9]+$/i, '')
    .replace(/[-_.]+/g, ' ')
    .trim()
  return words || 'Image'
}

/** The text and the language of a code block. A <pre> from raw HTML may have line breaks and no code element. */
function codeOf(pre: Element | undefined): { code: string; language?: string } {
  let code = ''
  let language: string | undefined
  if (pre) {
    visit(pre, (node) => {
      if (node.type === 'text') code += node.value
      if (node.type !== 'element') return
      if (node.tagName === 'br') code += '\n'
      const { className } = node.properties
      if (node.tagName === 'code' && Array.isArray(className)) {
        language ??= /^language-(.+)$/.exec(String(className[0]))?.[1]
      }
    })
  }
  return { code: code.replace(/\n$/, ''), ...(language && { language }) }
}

/** Whether a <pre> from raw HTML has links or images, which a block of code can not show */
function hasMore(pre: Element | undefined): boolean {
  let found = false
  if (pre) {
    visit(pre, 'element', ({ tagName }) => {
      if (tagName !== 'a' && tagName !== 'img') return
      found = true
      return EXIT
    })
  }
  return found
}

const HEADINGS: Components = {
  h1: ({ id, children }) => (
    <BlogHeading level="h2" variant="gradient" {...(id && { id })}>
      {children}
    </BlogHeading>
  ),
  h2: ({ id, children }) => (
    <BlogHeading level="h2" {...(id && { id })}>
      {children}
    </BlogHeading>
  ),
  h3: ({ id, children }) => (
    <BlogHeading level="h3" {...(id && { id })}>
      {children}
    </BlogHeading>
  ),
  h4: ({ id, children }) => (
    <BlogHeading level="h4" {...(id && { id })}>
      {children}
    </BlogHeading>
  ),
  h5: ({ id, children }) => (
    <BlogHeading level="h5" {...(id && { id })}>
      {children}
    </BlogHeading>
  ),
  h6: ({ id, children }) => (
    <BlogHeading level="h6" {...(id && { id })}>
      {children}
    </BlogHeading>
  ),
}

const OTHERS: Components = {
  // Blocks of code, and code within a line
  pre: ({ node, children }) =>
    hasMore(node) ? (
      <pre className="my-6 overflow-x-auto border border-border bg-background p-6 text-foreground text-[13px] sm:text-sm leading-6 font-mono">
        {children}
      </pre>
    ) : (
      <div className="my-6">
        <CodeBlock {...codeOf(node)} />
      </div>
    ),
  code: ({ children }) => (
    <code className="bg-muted/50 border border-border/50 rounded px-1.5 py-0.5 text-[13px] font-mono break-words">
      {children}
    </code>
  ),

  // Paragraphs
  p: ({ children }) => <p className="mb-5 leading-[1.75] text-foreground">{children}</p>,

  // Links
  a: ({ href, children }) => (
    <a
      href={href}
      className="text-blue-400 underline decoration-blue-400/50 underline-offset-2 hover:text-blue-300 hover:decoration-blue-300 transition-colors"
      target={href?.startsWith('http') ? '_blank' : undefined}
      rel={href?.startsWith('http') ? 'noopener noreferrer' : undefined}
    >
      {children}
    </a>
  ),

  // Images: READMEs often leave out alt text (badges, logos, raw <img> tags).
  img: ({ node: _node, alt, src, ...rest }) => (
    // biome-ignore lint/performance/noImgElement: outside images of unknown size
    <img src={src} alt={alt?.trim() || altFromSrc(src)} loading="lazy" {...rest} />
  ),

  // Lists
  ul: ({ children }) => <ul className="my-5 space-y-2 list-disc pl-7">{children}</ul>,
  ol: ({ children }) => <ol className="my-5 space-y-2 list-decimal pl-7">{children}</ol>,
  li: ({ children }) => <li className="leading-[1.75] text-foreground">{children}</li>,

  // Tables
  table: ({ children }) => (
    <div className="my-6 overflow-x-auto">
      <table className="w-full border-collapse border border-border text-sm">{children}</table>
    </div>
  ),
  thead: ({ children }) => <thead className="bg-muted/50">{children}</thead>,
  th: ({ children }) => (
    <th className="border border-border px-4 py-3 text-left font-semibold text-foreground">{children}</th>
  ),
  td: ({ children }) => <td className="border border-border px-4 py-3 text-foreground">{children}</td>,
  tr: ({ children }) => <tr className="border-b border-border hover:bg-muted/5">{children}</tr>,

  // Blockquotes
  blockquote: ({ children }) => (
    <blockquote className="border-l-4 border-l-blue-500 pl-4 py-1 my-5 bg-muted/20 rounded-r text-foreground/90">
      {children}
    </blockquote>
  ),

  // Horizontal rules
  hr: () => <hr className="border-t-2 border-border my-10" />,

  // Strong and emphasis
  strong: ({ children }) => <strong className="font-semibold text-foreground">{children}</strong>,
  em: ({ children }) => <em className="italic text-foreground">{children}</em>,

  // The boxes of a task list, the only input that the sanitizer leaves
  input: ({ checked }) => <input type="checkbox" checked={checked} disabled readOnly className="mr-2 cursor-default" />,
}

export function MarkdownContent({ content, linkBase, imageBase = linkBase }: MarkdownContentProps) {
  // Runs on every URL attribute, including those in raw HTML from rehype-raw.
  const urlTransform: UrlTransform = (url, key) =>
    defaultUrlTransform(resolveContentUrl(url, key === 'src' ? imageBase : linkBase))

  return (
    <div className="overflow-hidden">
      <ReactMarkdown
        remarkPlugins={[remarkGfm]}
        rehypePlugins={[
          rehypeRaw,
          [rehypeSanitize, SANITIZE_SCHEMA],
          [rehypeSrcSet, imageBase],
          rehypeSlug,
          [rehypeFollowIds, Object.keys(OTHERS)],
        ]}
        components={{ ...HEADINGS, ...OTHERS }}
        urlTransform={urlTransform}
      >
        {content}
      </ReactMarkdown>
    </div>
  )
}

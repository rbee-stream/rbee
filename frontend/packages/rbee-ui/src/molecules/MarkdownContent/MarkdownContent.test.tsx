import { render } from '@testing-library/react'
import { describe, expect, it } from 'vitest'
import { MarkdownContent, resolveContentUrl } from './MarkdownContent'

const BLOB = 'https://huggingface.co/org/Model-GGUF/blob/main/'
const RESOLVE = 'https://huggingface.co/org/Model-GGUF/resolve/main/'

describe('resolveContentUrl', () => {
  it('resolves relative paths against the source', () => {
    expect(resolveContentUrl('Model-Q4_K_M.gguf', BLOB)).toBe(`${BLOB}Model-Q4_K_M.gguf`)
    expect(resolveContentUrl('./assets/logo.png', RESOLVE)).toBe(`${RESOLVE}assets/logo.png`)
    expect(resolveContentUrl('/org/Other', BLOB)).toBe('https://huggingface.co/org/Other')
  })

  it('leaves absolute links, anchors and mail alone', () => {
    expect(resolveContentUrl('https://example.com/a', BLOB)).toBe('https://example.com/a')
    expect(resolveContentUrl('#usage', BLOB)).toBe('#usage')
    expect(resolveContentUrl('mailto:a@example.com', BLOB)).toBe('mailto:a@example.com')
  })

  it('treats a scheme-less www. address as an outside link', () => {
    expect(resolveContentUrl('www.liblib.art', 'https://civitai.com/models/1/')).toBe('https://www.liblib.art')
  })

  it('keeps relative paths when there is no source', () => {
    expect(resolveContentUrl('docs/setup.md', undefined)).toBe('docs/setup.md')
  })
})

describe('MarkdownContent', () => {
  it('points README links and images, including raw HTML, at the source repo', () => {
    const { container } = render(
      <MarkdownContent
        linkBase={BLOB}
        imageBase={RESOLVE}
        content={'[file](Model-Q4_K_M.gguf) ![](assets/plot.png)\n\n<img src="assets/logo.png">'}
      />,
    )
    expect(container.querySelector('a')?.getAttribute('href')).toBe(`${BLOB}Model-Q4_K_M.gguf`)
    const images = [...container.querySelectorAll('img')]
    expect(images.map((img) => img.getAttribute('src'))).toEqual([
      `${RESOLVE}assets/plot.png`,
      `${RESOLVE}assets/logo.png`,
    ])
    expect(images.map((img) => img.getAttribute('alt'))).toEqual(['plot', 'logo'])
  })

  it.each([
    ['assets/dark.png', `${RESOLVE}assets/dark.png`],
    ['a.png 1x,b.png 2x', `${RESOLVE}a.png 1x,${RESOLVE}b.png 2x`],
    ['a.png, https://a.b/c,d.png 640w', `${RESOLVE}a.png, https://a.b/c,d.png 640w`],
  ])('points the pictures of %s at the source repo', (srcset, expected) => {
    const { container } = render(
      <MarkdownContent
        linkBase={BLOB}
        imageBase={RESOLVE}
        content={`<picture><source media="(prefers-color-scheme: dark)" srcset="${srcset}"><img src="light.png"></picture>`}
      />,
    )
    expect(container.querySelector('source')?.getAttribute('srcset')).toBe(expected)
  })
})

describe('what people write in a README', () => {
  const show = (content: string) => render(<MarkdownContent content={content} />).container

  it('names an image after its file, also when that has a % of its own', () => {
    const images = [...show('<img src="100%.png">\n\n<img src="two%20words.png">').querySelectorAll('img')]
    expect(images.map((img) => img.getAttribute('alt'))).toEqual(['100%', 'two words'])
  })

  it('shows a block of code with its button to copy, with and without a language', () => {
    const container = show(
      '```\n{system}\n{prompt}\n```\n\n```c++\nint x;\n```\n\n<pre>one<br>two</pre>\n\nand `this` in a line',
    )
    const blocks = [...container.querySelectorAll('pre')]
    expect(blocks.map((pre) => [...pre.querySelectorAll('code > div')].map((line) => line.textContent))).toEqual([
      ['{system}', '{prompt}'],
      ['int x;'],
      ['one', 'two'],
    ])
    expect(container.querySelectorAll('button[aria-label^="Copy"]')).toHaveLength(3)
    expect(container.textContent).toContain('c++Copy')
    expect(container.querySelector('p > code')?.textContent).toBe('this')
  })

  it('shows a block of code whose language has the name of something that every object has', () => {
    const container = show('```constructor\nx=1\n```\n\n```__proto__\ny=2\n```\n\n```extend\nz=3\n```')
    expect([...container.querySelectorAll('pre')].map((pre) => pre.textContent)).toEqual(['x=1', 'y=2', 'z=3'])
  })

  it('keeps the links and images of preformatted text', () => {
    const pre = show('<pre>See <a href="https://a.b/">here</a> <img src="https://a.b/x.png"></pre>').querySelector(
      'pre',
    )
    expect(pre?.querySelector('a')?.getAttribute('href')).toBe('https://a.b/')
    expect(pre?.querySelector('img')?.getAttribute('src')).toBe('https://a.b/x.png')
    expect(pre?.className).toContain('overflow-x-auto')
  })

  it('gives headings the ids of GitHub, so that a table of contents works', () => {
    const container = show(
      '## What\'s new?\n\n## Use `rbee` now\n\n## Files\n\n## Files\n\n<h2 id="mine">Own</h2>\n\n[own](#mine)',
    )
    expect([...container.querySelectorAll('h2')].map((heading) => heading.id)).toEqual([
      'whats-new',
      'use-rbee-now',
      'files',
      'files-1',
      'user-content-mine',
    ])
    expect(container.querySelector('p > a')?.getAttribute('href')).toBe('#user-content-mine')
  })

  it('shows a task list without attributes of its own making', () => {
    const boxes = [...show('- [x] done\n- [ ] open').querySelectorAll('input')]
    expect(boxes.map((box) => box.checked)).toEqual([true, false])
    expect(boxes.some((box) => box.hasAttribute('node'))).toBe(false)
  })

  it('keeps what stands between two lines', () => {
    expect(show('---\n\nBefore the table\n\n| a |\n|---|\n| b |').textContent).toContain('Before the table')
  })
})

describe('MarkdownContent with hostile content', () => {
  const HOSTILE = [
    '<script>window.pwned = 1</script>',
    '<img src="https://example.com/x.png" onerror="window.pwned = 1">',
    '<a href="javascript:window.pwned = 1">raw link</a>',
    '[markdown link](javascript:window.pwned=1)',
    '<iframe src="https://example.com" srcdoc="<script>window.pwned = 1</script>"></iframe>',
    '<svg onload="window.pwned = 1"><script>window.pwned = 1</script><circle r="1" /></svg>',
    '<style>body { display: none }</style>',
    '<p style="position: fixed" onclick="window.pwned = 1">text</p>',
    '<form action="https://example.com"><button formaction="javascript:window.pwned = 1">send</button></form>',
    '<object data="https://example.com"></object><embed src="https://example.com"><base href="https://example.com">',
  ].join('\n\n')

  it('renders none of it', () => {
    const { container } = render(<MarkdownContent content={HOSTILE} />)
    expect(container.querySelector('script, iframe, svg, style, form, button, object, embed, base')).toBeNull()
    const attributes = [...container.querySelectorAll('*')].flatMap((el) => [...el.attributes])
    expect(attributes.filter((a) => /^on|^style$|^srcdoc$/i.test(a.name) || /javascript:/i.test(a.value))).toEqual([])
    expect(container.textContent).not.toMatch(/pwned|display: none/)
    expect(container.querySelector('img')?.getAttribute('src')).toBe('https://example.com/x.png')
  })

  it('keeps links within the page working', () => {
    const { container } = render(
      <MarkdownContent
        content={
          '[one](#files)\n\n[two](#how-to-run)\n\n<div id="files">Files</div>\n\n<a id="how-to-run"></a>\n\n## How to run'
        }
      />,
    )
    const targets = [...container.querySelectorAll('p > a[href]')].map(
      (a) => container.querySelector(a.getAttribute('href') ?? '')?.firstChild?.textContent,
    )
    expect(targets).toEqual(['Files', 'How to run'])
  })
})

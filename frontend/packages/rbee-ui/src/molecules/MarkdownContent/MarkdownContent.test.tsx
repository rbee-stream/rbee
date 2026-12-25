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
        asCard={false}
        linkBase={BLOB}
        imageBase={RESOLVE}
        markdown={'[file](Model-Q4_K_M.gguf) ![](assets/plot.png)\n\n<img src="assets/logo.png">'}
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

  it.each(['markdown', 'html'] as const)('renders none of it from `%s`', (prop) => {
    const { container } = render(<MarkdownContent asCard={false} {...{ [prop]: HOSTILE }} />)
    expect(container.querySelector('script, iframe, svg, style, form, button, object, embed, base')).toBeNull()
    const attributes = [...container.querySelectorAll('*')].flatMap((el) => [...el.attributes])
    expect(attributes.filter((a) => /^on|^style$|^srcdoc$/i.test(a.name) || /javascript:/i.test(a.value))).toEqual([])
    expect(container.textContent).not.toMatch(/pwned|display: none/)
    expect(container.querySelector('img')?.getAttribute('src')).toBe('https://example.com/x.png')
  })

  it('keeps links within the page working', () => {
    const { container } = render(
      <MarkdownContent
        asCard={false}
        markdown={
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

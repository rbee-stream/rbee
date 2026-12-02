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
    expect(images.map((img) => img.getAttribute('src'))).toEqual([`${RESOLVE}assets/plot.png`, `${RESOLVE}assets/logo.png`])
    expect(images.map((img) => img.getAttribute('alt'))).toEqual(['plot', 'logo'])
  })
})

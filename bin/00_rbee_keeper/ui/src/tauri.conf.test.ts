import { readFileSync } from 'node:fs'
import path from 'node:path'
import { resolveConfig } from 'vite'
import { expect, it } from 'vitest'

const ui = path.resolve(__dirname, '..')
const keeper = path.resolve(ui, '..')
const { build, app } = JSON.parse(readFileSync(path.join(keeper, 'tauri.conf.json'), 'utf8'))
const csp: Record<string, string> = app.security.csp
const [capability] = app.security.capabilities

it('takes the page from where its build puts it, and in development from its server', async () => {
  const config = await resolveConfig({ root: ui, configFile: path.join(ui, 'vite.config.ts') }, 'build')
  expect(path.resolve(keeper, build.frontendDist)).toBe(path.resolve(ui, config.build.outDir))
  expect(build.devUrl).toBe(`http://${config.server.host}:${config.server.port}`)
})

it('allows each call that the titlebar makes, and nothing to a website', () => {
  const titlebar = readFileSync(path.join(ui, 'src/components/CustomTitlebar.tsx'), 'utf8')
  const calls = [...titlebar.matchAll(/appWindow\?\.(\w+)\(/g)].map(([, call = '']) => call)
  expect(calls).toEqual(['minimize', 'toggleMaximize', 'close'])
  expect(titlebar).toContain('data-tauri-drag-region')
  for (const call of [...calls, 'startDragging']) {
    const name = call.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`)
    expect(capability.permissions).toContain(`core:window:allow-${name}`)
  }
  expect(capability.remote).toBeUndefined()
  expect(csp['script-src']).toBe("'self'")
})

it('lets the page load its fonts', () => {
  const css = readFileSync(path.resolve(keeper, '../../frontend/packages/rbee-ui/src/tokens/fonts.css'), 'utf8')
  const origins = (pattern: RegExp) => [...css.matchAll(pattern)].map(([, url = '']) => new URL(url).origin)
  const [sheets, fonts] = [origins(/@import url\("(.+?)"\)/g), origins(/src: url\("(.+?)"\)/g)]
  expect([sheets.length, fonts.length]).toEqual([1, 2])
  for (const origin of sheets) expect(csp['style-src']?.split(' ')).toContain(origin)
  // Google's style sheet takes its files from there.
  for (const origin of [...fonts, 'https://fonts.gstatic.com']) expect(csp['font-src']?.split(' ')).toContain(origin)
})

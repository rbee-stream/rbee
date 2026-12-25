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

it('has the pages of the queen and the hive from their own servers in development only', async () => {
  const load = (root: string, command: 'serve' | 'build') =>
    resolveConfig({ root, configFile: path.join(root, 'vite.config.ts') }, command)
  const bin = path.resolve(keeper, '..')
  const queen = await load(path.join(bin, '10_queen_rbee/ui/app'), 'serve')
  const hive = await load(path.join(bin, '20_rbee_hive/ui/app'), 'serve')
  const pages = (await load(ui, 'serve')).define?.['import.meta.env.DEV_PAGES']
  expect(JSON.parse(pages)).toEqual({
    queen: `http://localhost:${queen.server.port}`,
    hive: `http://localhost:${hive.server.port}`,
  })
  expect((await load(ui, 'build')).define ?? {}).not.toHaveProperty(['import.meta.env.DEV_PAGES'])
})

it('allows each call that the titlebar makes, and nothing to a website', () => {
  const titlebar = readFileSync(path.join(ui, 'src/components/CustomTitlebar.tsx'), 'utf8')
  const calls = [...titlebar.matchAll(/getCurrentWindow\(\)\.(\w+)\(/g)].map(([, call = '']) => call)
  expect(calls).toEqual(['minimize', 'toggleMaximize', 'close'])
  expect(titlebar).toContain('data-tauri-drag-region')
  for (const call of [...calls, 'startDragging']) {
    const name = call.replace(/[A-Z]/g, (letter) => `-${letter.toLowerCase()}`)
    expect(capability.permissions).toContain(`core:window:allow-${name}`)
  }
  expect(capability.remote).toBeUndefined()
  expect(csp['script-src']).toBe("'self'")
})

it('starts the pages of the queen and the hive too when it starts its own', () => {
  const root = path.resolve(keeper, '../..')
  const { scripts } = JSON.parse(readFileSync(path.join(root, 'package.json'), 'utf8'))
  expect(build.beforeDevCommand).toBe('pnpm -w run dev:keeper')
  for (const name of ['keeper-ui', 'queen-rbee-ui', 'rbee-hive-ui']) {
    expect(scripts['dev:keeper']).toContain(`--filter=@rbee/${name}`)
  }
})

it('takes fonts and styles from itself only', () => {
  expect(csp['font-src']).toBe("'self'")
  expect(csp['style-src']).not.toContain('http')
})

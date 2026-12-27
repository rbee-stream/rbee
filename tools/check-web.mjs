// Fails when the web workspace has something that nothing uses:
//   - a file of @rbee/ui, or of the marketplace's components and lib, that no app reaches through its imports
//   - a file of @rbee/ui that needs Next, which the pages of the queen, the hive and the keeper do not have
//   - an export of @rbee/ui that is no file
//   - a style sheet that nothing imports, or that takes a font, a picture or another sheet from the internet
//   - an app that does not have exactly one sheet of its own with that of @rbee/ui in it: of two sheets with Tailwind's
//     classes, a plain class of the later one beats a responsive class of the other
//   - a --filter in the root package.json for a package that is not there, or a workspace folder that is not there
// frontend/apps/admin and frontend/apps/commercial are private submodules that CI does not fetch, and rbee does not
// ship them. What only they use is listed in only-for-submodule-apps.json of @rbee/ui, and goes with them.
import { existsSync, globSync, readFileSync, statSync } from 'node:fs'
import { dirname, join, relative } from 'node:path'
import * as ts from 'typescript/ast'
import { API } from 'typescript/sync'

const root = join(import.meta.dirname, '..')
const SUBMODULES = { '@rbee/admin': 'frontend/apps/admin', '@rbee/commercial': 'frontend/apps/commercial' }
const UI = join(root, 'frontend/packages/rbee-ui')
const MARKETPLACE = join(root, 'frontend/apps/marketplace')
const ONLY_FOR_SUBMODULES = join(UI, 'only-for-submodule-apps.json')

const readJson = (path) => JSON.parse(readFileSync(path, 'utf8'))
const isFile = (path) => statSync(path, { throwIfNoEntry: false })?.isFile() ?? false
const isBeside = (path) => /\.(test|spec|stories)\.tsx?$|\.d\.ts$/.test(path)
/** Named by next.config.ts */
const NAMED = [join(MARKETPLACE, 'lib/image-loader.ts')]
const find = (folder, pattern) =>
  globSync(pattern, { cwd: folder, exclude: (path) => /(^|\/)(node_modules|dist|out|\.[^/]+)$/.test(path) }).map(
    (path) => join(folder, path),
  )

const uiExports = readJson(join(UI, 'package.json')).exports

function resolveUi(specifier) {
  const path = `.${specifier.slice('@rbee/ui'.length)}`
  if (uiExports[path]) return join(UI, uiExports[path])
  // As Node does: of the patterns that fit, the longest one
  const pattern = Object.keys(uiExports)
    .filter((key) => key.endsWith('*') && path.startsWith(key.slice(0, -1)))
    .sort((a, b) => b.length - a.length)[0]
  return pattern && join(UI, uiExports[pattern].replace('*', path.slice(pattern.length - 1)))
}

/** The file that an import names, if it is one of the workspace that is checked */
function resolve(specifier, from) {
  let path
  if (specifier.startsWith('@rbee/ui/')) path = resolveUi(specifier)
  else if (specifier.startsWith('.')) path = join(dirname(from), specifier)
  else if (specifier.startsWith('@/')) {
    const app = Object.values(APPS).find((app) => from.startsWith(`${app}/`))
    path = app && [join(app, specifier.slice(2)), join(app, 'src', specifier.slice(2))]
  }
  if (!path) return undefined
  return [path]
    .flat()
    .flatMap((path) => [path, `${path}.ts`, `${path}.tsx`, join(path, 'index.ts')])
    .find(isFile)
}

const typescript = new API()
const parsed = new Map()

/** What a file imports ({ file, names }, without names for all of it), and what it exports from others */
function parse(path) {
  if (parsed.has(path)) return parsed.get(path)
  const result = { imports: [], reexports: [], names: new Set() }
  parsed.set(path, result)
  if (!/\.(tsx?|mjs)$/.test(path)) return result
  const text = readFileSync(path, 'utf8')
  const source = typescript.createSourceFile(path, text).sourceFile
  const use = (specifier, names) => {
    const file = resolve(specifier.text, path)
    if (file) result.imports.push({ file, names })
  }
  const visit = (node) => {
    if (ts.isImportDeclaration(node)) {
      const bindings = node.importClause?.namedBindings
      const names = bindings && ts.isNamedImports(bindings) ? bindings.elements : undefined
      use(
        node.moduleSpecifier,
        names?.map((name) => (name.propertyName ?? name.name).text),
      )
    } else if (ts.isExportDeclaration(node) && node.moduleSpecifier) {
      const file = resolve(node.moduleSpecifier.text, path)
      const named = node.exportClause && ts.isNamedExports(node.exportClause) ? node.exportClause.elements : undefined
      if (file && named) {
        for (const { name, propertyName } of named) {
          result.reexports.push({ file, as: name.text, name: (propertyName ?? name).text })
        }
      } else if (file) result.reexports.push({ file })
    } else if (ts.isImportTypeNode(node)) {
      use(node.argument.literal, node.qualifier && [node.qualifier.getText()])
    } else if (ts.isCallExpression(node) && node.expression.kind === ts.SyntaxKind.ImportKeyword) {
      if (ts.isStringLiteral(node.arguments[0])) use(node.arguments[0])
    }
    node.forEachChild(visit)
  }
  visit(source)
  for (const statement of source.statements) {
    if (ts.isExportDeclaration(statement) && !statement.moduleSpecifier && statement.exportClause) {
      for (const { name } of statement.exportClause.elements) result.names.add(name.text)
    }
    if (!ts.canHaveModifiers(statement)) continue
    if (!statement.modifiers?.some((modifier) => modifier.kind === ts.SyntaxKind.ExportKeyword)) continue
    if (ts.isVariableStatement(statement)) {
      for (const { name } of statement.declarationList.declarations) result.names.add(name.getText())
    } else if (statement.name) result.names.add(statement.name.text)
  }
  return result
}

/** The file that declares `name`, for one who imports it from `path` */
function declares(path, name) {
  const { names, reexports } = parse(path)
  if (names.has(name)) return path
  for (const from of reexports) {
    if (from.as && from.as !== name) continue
    const found = declares(from.file, from.name ?? name)
    if (found) return found
  }
  return undefined
}

/** Only passes on what other files declare */
const isBarrel = (path) => path.endsWith('/index.ts') && parse(path).names.size === 0

function reach(roots) {
  const reached = new Set()
  const open = [...roots]
  while (open.length > 0) {
    const path = open.pop()
    if (reached.has(path)) continue
    reached.add(path)
    for (const { file, names } of parse(path).imports) {
      if (names) open.push(...names.map((name) => declares(file, name)).filter(Boolean))
      else open.push(file, ...parse(file).reexports.map((from) => from.file))
    }
  }
  return reached
}

const APPS = Object.fromEntries(
  [
    ...['frontend/apps/marketplace', 'frontend/apps/user-docs', ...Object.values(SUBMODULES)],
    ...['bin/00_rbee_keeper/ui', 'bin/10_queen_rbee/ui/app', 'bin/20_rbee_hive/ui/app'],
  ].map((folder) => [folder, join(root, folder)]),
)
/** The files of an app from which its program starts, or that only its framework names */
const rootsOf = (folder) =>
  find(APPS[folder], '**/*.{ts,tsx,mjs}').filter(
    (path) =>
      !isBeside(path) && !(APPS[folder] === MARKETPLACE && /^(components|lib)\//.test(relative(MARKETPLACE, path))),
  )
const short = (path) => relative(root, path)
/** A part of @rbee/ui: a folder like atoms/Button, or a single file like icons/BeeMark.tsx */
const unitOf = (path) => {
  const [group, name, ...rest] = relative(join(UI, 'src'), path).split('/')
  return rest.length > 0 && group === 'marketplace' ? [group, name, rest[0]].join('/') : `${group}/${name}`
}

const problems = []

const SHIPPED_APPS = Object.keys(APPS).filter((folder) => !Object.values(SUBMODULES).includes(folder))
const shipped = reach(SHIPPED_APPS.flatMap(rootsOf).concat(NAMED))
const files = (folder, pattern) =>
  find(folder, pattern).filter((path) => !isBeside(path) && !isBarrel(path) && !shipped.has(path))
for (const path of files(MARKETPLACE, '{components,lib}/**/*.{ts,tsx}'))
  problems.push(`${short(path)}: nothing uses it`)

const unused = files(UI, 'src/*/**/*.{ts,tsx}').filter((path) => !path.startsWith(join(UI, 'src/test/')))
const listed = new Set(readJson(ONLY_FOR_SUBMODULES))
for (const path of unused) if (!listed.has(unitOf(path))) problems.push(`${short(path)}: no app uses it`)
const unusedUnits = new Set(unused.map(unitOf))
for (const unit of listed) {
  if (!unusedUnits.has(unit))
    problems.push(`${short(ONLY_FOR_SUBMODULES)}: ${unit} is not there, or a shipped app uses it`)
}
const submodules = Object.values(SUBMODULES)
if (submodules.every((folder) => existsSync(join(root, folder, 'package.json')))) {
  const theirs = new Set([...reach(submodules.flatMap(rootsOf))].filter((path) => path.startsWith(UI)).map(unitOf))
  for (const unit of listed)
    if (!theirs.has(unit)) problems.push(`${short(UI)}/src/${unit}: no app uses it, also not a submodule`)
}

for (const path of shipped) {
  if (path.startsWith(UI) && /from 'next[/']/.test(readFileSync(path, 'utf8')))
    problems.push(`${short(path)}: needs Next`)
}

const styled = [...SHIPPED_APPS.map((folder) => APPS[folder]), UI]
const importedCss = new Set()
for (const path of styled.flatMap((folder) => find(folder, '{,.storybook/}**/*.{ts,tsx,css}'))) {
  for (const [, specifier] of readFileSync(path, 'utf8').matchAll(
    /^(?:@import |import .*)["'](.+\.css|@rbee\/ui\/globals)["']/gm,
  )) {
    importedCss.add(resolve(specifier, path))
  }
}
for (const folder of SHIPPED_APPS) {
  const imports = find(APPS[folder], '**/*.{ts,tsx}').flatMap((path) =>
    [...readFileSync(path, 'utf8').matchAll(/^import .*'(.+\.css)'$/gm)].map(([, specifier]) => [specifier, path]),
  )
  const own = imports.map(([specifier, path]) => resolve(specifier, path)).filter(Boolean)
  if (own.length !== 1 || !/^@import "@rbee\/ui\/globals";$/m.test(readFileSync(own[0], 'utf8')))
    problems.push(`${folder}: must have one style sheet, which imports @rbee/ui/globals`)
}
for (const path of styled.flatMap((folder) => find(folder, '**/*.css'))) {
  if (!importedCss.has(path)) problems.push(`${short(path)}: nothing imports it`)
  if (/(@import\s+|url\(\s*)["']?(https?:)?\/\//i.test(readFileSync(path, 'utf8')))
    problems.push(`${short(path)}: needs the internet`)
}

for (const [name, target] of Object.entries(uiExports)) {
  if (globSync(target, { cwd: UI }).length === 0)
    problems.push(`${short(UI)}/package.json: the export ${name} is no file`)
}

const workspace = readFileSync(join(root, 'pnpm-workspace.yaml'), 'utf8')
const folders = [...workspace.matchAll(/^ +- (\S+)$/gm)].map(([, folder]) => folder)
const names = new Set(Object.keys(SUBMODULES))
for (const folder of folders) {
  if (isFile(join(root, folder, 'package.json'))) names.add(readJson(join(root, folder, 'package.json')).name)
  else if (!submodules.includes(folder)) problems.push(`pnpm-workspace.yaml: ${folder} has no package`)
}
for (const [script, command] of Object.entries(readJson(join(root, 'package.json')).scripts)) {
  for (const [, name] of command.matchAll(/--filter[= ](\S+)/g)) {
    if (!names.has(name)) problems.push(`package.json: ${script} names ${name}, which is no package of the workspace`)
  }
}

typescript.close()
for (const problem of problems) console.error(problem)
process.exitCode = problems.length > 0 ? 1 : 0

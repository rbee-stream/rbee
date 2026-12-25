import { readFileSync } from 'node:fs'
import path from 'node:path'
import { expect, test } from 'vitest'

// Two sheets of Tailwind utilities undo each other's responsive classes: a plain class of the later one wins.
test('the site has one style sheet, with the classes of @rbee/ui and of the app', () => {
  const read = (file: string) => readFileSync(path.join(import.meta.dirname, file), 'utf8')
  expect(read('layout.tsx').match(/^import '.*\.css'$/gm)).toEqual(["import './globals.css'"])
  expect(read('globals.css').match(/^@(import|source) .*$/gm)).toEqual([
    '@import "@rbee/ui/globals";',
    '@import "tw-animate-css";',
    '@source "../app/**/*.{ts,tsx}";',
    '@source "../components/**/*.{ts,tsx}";',
  ])
})

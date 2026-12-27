import path from 'node:path'
import { page } from '@repo/vite-config'
import { defineConfig, type ViteUserConfig } from 'vitest/config'
import queen from '../../10_queen_rbee/ui/app/vite.config.ts'
import hive from '../../20_rbee_hive/ui/app/vite.config.ts'
import tauri from '../tauri.conf.json' with { type: 'json' }

const devPage = (config: ViteUserConfig) => `http://localhost:${config.server?.port}`

export default defineConfig(({ command }) => ({
  ...page,
  resolve: { alias: { '@': path.resolve(import.meta.dirname, './src') } },
  server: {
    // Must be localhost and not 127.0.0.1, for the permissions that Tauri gives a page
    host: 'localhost',
    // Where Tauri opens the window in development
    port: Number(new URL(tauri.build.devUrl).port),
    strictPort: true,
  },
  ...(command === 'serve' && {
    define: { 'import.meta.env.DEV_PAGES': JSON.stringify({ queen: devPage(queen), hive: devPage(hive) }) },
  }),
}))

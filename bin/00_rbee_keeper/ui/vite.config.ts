import path from 'node:path'
import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { defineConfig, type UserConfig } from 'vite'
import queen from '../../10_queen_rbee/ui/app/vite.config.ts'
import hive from '../../20_rbee_hive/ui/app/vite.config.ts'
import tauri from '../tauri.conf.json' with { type: 'json' }

const devPage = (config: UserConfig) => `http://localhost:${config.server?.port}`

// https://vite.dev/config/
export default defineConfig(({ command }) => ({
  resolve: {
    alias: {
      '@': path.resolve(__dirname, './src'),
    },
  },
  server: {
    // Must be localhost and not 127.0.0.1, for the permissions that Tauri gives a page
    host: 'localhost',
    // Where Tauri opens the window in development
    port: Number(new URL(tauri.build.devUrl).port),
    strictPort: true,
  },
  optimizeDeps: {
    force: true, // Force dependency pre-bundling on server start
  },
  plugins: [
    tailwindcss(), // Official Tailwind v4 Vite plugin (must be first)
    react({
      babel: {
        plugins: [['babel-plugin-react-compiler']],
      },
    }),
  ],
  build: {
    cssMinify: false, // Disable CSS minification to avoid lightningcss issues with Tailwind
  },
  define: {
    'process.env': {}, // Polyfill for libraries that check process.env
    ...(command === 'serve' && {
      'import.meta.env.DEV_PAGES': JSON.stringify({ queen: devPage(queen), hive: devPage(hive) }),
    }),
  },
}))

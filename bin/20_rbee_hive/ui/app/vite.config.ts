import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

// Host stays the page's own, so that the hive sees a page of its own origin. Vite changes it for a plain string.
const HIVE = { target: 'http://localhost:7835', changeOrigin: false }

// https://vite.dev/config/
export default defineConfig({
  server: {
    port: 7845, // rbee-hive UI dev server
    strictPort: true,
    proxy: { '/v1': HIVE, '/health': HIVE },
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
  },
})

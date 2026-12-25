import { QUEEN_PORT } from '@rbee/client/generated'
import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import { defineConfig } from 'vite'

// Host stays the page's own, so that the queen sees a page of its own origin. Vite changes it for a plain string.
const QUEEN = { target: `http://localhost:${QUEEN_PORT}`, changeOrigin: false }

// https://vite.dev/config/
export default defineConfig({
  server: {
    port: 7844,
    strictPort: true,
    proxy: { '/v1': QUEEN, '/health': QUEEN },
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

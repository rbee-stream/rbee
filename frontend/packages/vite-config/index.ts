// The Vite and Vitest settings of the pages of the queen, the hive and the desktop app
import tailwindcss from '@tailwindcss/vite'
import react from '@vitejs/plugin-react'
import compiler from 'babel-plugin-react-compiler'
import type { ViteUserConfig } from 'vitest/config'

export const page = {
  plugins: [tailwindcss(), react({ babel: { plugins: [compiler] } })],
  test: { environment: 'jsdom', include: ['src/**/*.test.{ts,tsx}'] },
} satisfies ViteUserConfig

/** The page that a daemon has inside. In development it has a server of its own, on `port`. */
export function daemonPage(port: number, daemonPort: number) {
  // Host stays the page's own, so that the daemon sees a page of its own origin. Vite changes it for a plain string.
  const daemon = { target: `http://localhost:${daemonPort}`, changeOrigin: false }
  return {
    ...page,
    server: { port, strictPort: true, proxy: { '/v1': daemon, '/health': daemon } },
  } satisfies ViteUserConfig
}

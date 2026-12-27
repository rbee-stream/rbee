// The Vite and Vitest settings of the pages of the queen, the hive and the desktop app
import babel from '@rolldown/plugin-babel'
import tailwindcss from '@tailwindcss/vite'
import react, { reactCompilerPreset } from '@vitejs/plugin-react'
import type { ViteUserConfig } from 'vitest/config'

export const page = {
  // With Babel 7: the compiler skips every component with a default value in its props when it runs in Babel 8.
  plugins: [tailwindcss(), react(), babel({ presets: [reactCompilerPreset()] })],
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

import { QUEEN_PORT } from '@rbee/client/generated'
import { daemonPage } from '@repo/vite-config'
import { defineConfig } from 'vitest/config'

export default defineConfig(daemonPage(7844, QUEEN_PORT))

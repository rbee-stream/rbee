import type { NextConfig } from 'next'
import nextra from 'nextra'

const nextConfig: NextConfig = {
  output: 'export',
  images: {
    unoptimized: true,
  },
  turbopack: {
    // Nextra's own alias for this does not work since Next.js 16
    resolveAlias: { 'next-mdx-import-source-file': './mdx-components.tsx' },
  },
  // Transpile workspace packages
  transpilePackages: ['@rbee/ui'],
  // `next dev` would write an AGENTS.md here.
  agentRules: false,
  experimental: {
    agentUpgrade: false,
    optimizePackageImports: ['@rbee/ui'],
  },
}

const withNextra = nextra({
  defaultShowCopyCode: true,
})

export default withNextra(nextConfig)

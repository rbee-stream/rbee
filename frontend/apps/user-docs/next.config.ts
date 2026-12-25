import type { NextConfig } from 'next'
import nextra from 'nextra'

const nextConfig: NextConfig = {
  output: 'export',
  images: {
    unoptimized: true,
  },
  // Transpile workspace packages
  transpilePackages: ['@rbee/ui'],
  experimental: {
    optimizePackageImports: ['@rbee/ui'],
  },
}

const withNextra = nextra({
  defaultShowCopyCode: true,
  search: {
    codeblocks: false,
  },
})

export default withNextra(nextConfig)

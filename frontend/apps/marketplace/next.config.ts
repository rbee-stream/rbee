import type { NextConfig } from 'next'
import { INSTALL_PATHS, INSTALLER_URL } from './lib/constants'

// Second layer behind the sanitizer in @rbee/ui's MarkdownContent: this origin holds the visitor's
// hive pairing tokens. No nonces, because worker.ts keeps rendered pages at the edge and visitors
// would share them. connect-src stays open: a hive can be at any address the visitor types.
const contentSecurityPolicy = [
  "object-src 'none'",
  "base-uri 'none'",
  "frame-ancestors 'none'",
  "form-action 'self'",
  // React and Turbopack use eval in `next dev` only.
  `script-src 'self' 'unsafe-inline'${process.env.NODE_ENV === 'development' ? " 'unsafe-eval'" : ''}`,
].join('; ')

const nextConfig: NextConfig = {
  // `next dev` would write an AGENTS.md here.
  agentRules: false,
  experimental: { agentUpgrade: false },
  async headers() {
    return [{ source: '/:path*', headers: [{ key: 'Content-Security-Policy', value: contentSecurityPolicy }] }]
  },
  // `curl -fsSL https://rbee.stream/install | sh` runs the installer from the latest release.
  async redirects() {
    return INSTALL_PATHS.map((source) => ({ source, destination: INSTALLER_URL, permanent: false }))
  },
  images: {
    // Resizes CivitAI images through their CDN; see lib/image-loader.ts.
    loader: 'custom',
    loaderFile: './lib/image-loader.ts',
    remotePatterns: [
      {
        protocol: 'https',
        hostname: 'image.civitai.com',
      },
    ],
  },
}

export default nextConfig

// Enable calling `getCloudflareContext()` in `next dev`.
// See https://opennext.js.org/cloudflare/bindings#local-access-to-bindings.
import { initOpenNextCloudflareForDev } from '@opennextjs/cloudflare'

if (process.env.NODE_ENV === 'development') {
  initOpenNextCloudflareForDev()
}

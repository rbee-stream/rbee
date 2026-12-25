// Addresses of the rbee sites, in development and in production. Used only by the private apps commercial and admin
// (submodules) and by the footer of @rbee/ui, which only they show.

/**
 * Environment detection
 */
export const isDev = process.env.NODE_ENV === 'development'
export const isProd = process.env.NODE_ENV === 'production'
export const isTest = process.env.NODE_ENV === 'test'

/** The dev server of each site, as in the `dev` script of its package.json */
export const PORTS = {
  commercial: 7822,
  marketplace: 7823,
  userDocs: 7824,
} as const

/**
 * Production URLs (defaults)
 */
const PROD_URLS = {
  // rbee.stream is one site: marketing, model catalog and machine manager.
  commercial: 'https://rbee.stream',
  marketplace: 'https://rbee.stream',
  docs: 'https://docs.rbee.stream',
  github: 'https://github.com/rbee-stream/rbee',
} as const

/**
 * Development URLs (auto-generated from ports)
 */
const DEV_URLS = {
  commercial: `http://localhost:${PORTS.commercial}`,
  marketplace: `http://localhost:${PORTS.marketplace}`,
  docs: `http://localhost:${PORTS.userDocs}`,
  github: PROD_URLS.github, // GitHub is always production
} as const

/**
 * Get URL based on environment with optional override
 */
function getUrl(key: keyof typeof PROD_URLS, envVar?: string): string {
  // 1. Check environment variable override
  if (envVar && process.env[envVar]) {
    return process.env[envVar]
  }

  // 2. Auto-detect based on NODE_ENV
  if (isDev) {
    return DEV_URLS[key]
  }

  // 3. Fall back to production
  return PROD_URLS[key]
}

/**
 * Environment configuration with automatic dev/prod detection
 */
export const env = {
  // URLs with automatic dev/prod switching
  commercialUrl: getUrl('commercial', 'NEXT_PUBLIC_SITE_URL'),
  marketplaceUrl: getUrl('marketplace', 'NEXT_PUBLIC_MARKETPLACE_URL'),
  docsUrl: getUrl('docs', 'NEXT_PUBLIC_DOCS_URL'),
  githubUrl: getUrl('github', 'NEXT_PUBLIC_GITHUB_URL'),

  // Contact emails (always production)
  legalEmail: process.env.NEXT_PUBLIC_LEGAL_EMAIL || 'legal@rbee.stream',
  supportEmail: process.env.NEXT_PUBLIC_SUPPORT_EMAIL || 'support@rbee.stream',

  // Environment flags
  isDev,
  isProd,
  isTest,
} as const

/**
 * URL helper functions for consistent URL generation
 */
export const urls = {
  // Main sites
  commercial: env.commercialUrl,
  marketplace: {
    home: env.marketplaceUrl,
    models: `${env.marketplaceUrl}/models`,
    llmModels: `${env.marketplaceUrl}/models`,
    sdModels: `${env.marketplaceUrl}/models?type=sd`,
    workers: `${env.marketplaceUrl}/workers`,
    llmWorkers: `${env.marketplaceUrl}/workers`,
    imageWorkers: `${env.marketplaceUrl}/workers?type=image`,
    model: (slug: string) => `${env.marketplaceUrl}/models/${slug}`,
    worker: (slug: string) => `${env.marketplaceUrl}/workers/${slug}`,
  },
  docs: env.docsUrl,
  github: {
    repo: env.githubUrl,
    docs: `${env.githubUrl}/tree/main/docs`,
    issues: `${env.githubUrl}/issues`,
    discussions: `${env.githubUrl}/discussions`,
  },
  contact: {
    legal: `mailto:${env.legalEmail}`,
    support: `mailto:${env.supportEmail}`,
  },
} as const

/**
 * CORS origins for API configuration
 */
export const corsOrigins = {
  development: [DEV_URLS.commercial, DEV_URLS.marketplace, DEV_URLS.docs],
  production: [PROD_URLS.commercial, PROD_URLS.marketplace, PROD_URLS.docs],
  all: [...new Set([...Object.values(DEV_URLS), ...Object.values(PROD_URLS)])],
} as const

// Build-time validation and logging (only in development, server-side only)
if (
  isDev &&
  typeof globalThis !== 'undefined' &&
  typeof (globalThis as Record<string, unknown>).window === 'undefined'
) {
  console.log('[env-config] Environment configuration loaded:', {
    NODE_ENV: process.env.NODE_ENV,
    commercialUrl: env.commercialUrl,
    marketplaceUrl: env.marketplaceUrl,
    docsUrl: env.docsUrl,
    githubUrl: env.githubUrl,
  })

  // TEAM-XXX: Warn if .env.local contains production URLs in development
  const hasProductionUrls =
    /rbee\.(dev|stream)/.test(process.env.NEXT_PUBLIC_SITE_URL ?? '') ||
    /rbee\.(dev|stream)/.test(process.env.NEXT_PUBLIC_MARKETPLACE_URL ?? '') ||
    /rbee\.(dev|stream)/.test(process.env.NEXT_PUBLIC_DOCS_URL ?? '')

  if (hasProductionUrls) {
    console.warn('')
    console.warn('⚠️  WARNING: .env.local contains production URLs!')
    console.warn('⚠️  Development links will go to production instead of localhost.')
    console.warn('⚠️  Update .env.local to use localhost URLs:')
    console.warn('⚠️    NEXT_PUBLIC_SITE_URL=http://localhost:7822')
    console.warn('⚠️    NEXT_PUBLIC_MARKETPLACE_URL=http://localhost:7823')
    console.warn('⚠️    NEXT_PUBLIC_DOCS_URL=http://localhost:7824')
    console.warn('')
  }
}

// Export types for TypeScript
export type Environment = typeof env
export type URLs = typeof urls

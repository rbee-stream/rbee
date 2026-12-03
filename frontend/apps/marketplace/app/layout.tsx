// rbee.stream: model catalog plus a manager for the user's own machines.
import type { Metadata, Viewport } from 'next'
import type React from 'react'
// App CSS first (Tailwind JIT for app files), then @rbee/ui's pre-built tokens and fonts.
import './globals.css'
import '@rbee/ui/styles.css'
import { ThemeProvider } from '@/components/providers/ThemeProvider'
import { SiteFooter } from '@/components/site/SiteFooter'
import { SiteNav } from '@/components/site/SiteNav'
import { SITE } from '@/lib/seo'

// Defaults only. Each page sets its own canonical URL and share card with pageMetadata(), so that
// no page inherits another page's canonical.
export const metadata: Metadata = {
  metadataBase: new URL(SITE.url),
  title: {
    default: SITE.homeTitle,
    template: `%s · ${SITE.name}`,
  },
  description: SITE.description,
  applicationName: SITE.name,
  icons: {
    icon: [{ url: '/favicon.svg', type: 'image/svg+xml' }],
    apple: [{ url: '/apple-touch-icon.png', sizes: '180x180' }],
  },
  openGraph: {
    type: 'website',
    siteName: SITE.name,
    locale: 'en_US',
    images: [{ url: '/og/default.png', width: 1200, height: 630, alt: `${SITE.name}: ${SITE.tagline}` }],
  },
  twitter: { card: 'summary_large_image', images: ['/og/default.png'] },
}

export const viewport: Viewport = {
  themeColor: '#0b1220',
  colorScheme: 'dark',
}

export default function RootLayout({
  children,
}: Readonly<{
  children: React.ReactNode
}>) {
  return (
    <html lang="en" suppressHydrationWarning>
      <head>
        {/* statsfor.app: cookieless visit counts, served by this domain. */}
        <script defer src="/_a/t.js" />
      </head>
      {/* font-sans: the shared Tailwind config defaults body text to IBM Plex Serif. */}
      <body className="flex min-h-screen flex-col bg-background font-sans text-foreground antialiased">
        <ThemeProvider attribute="class" forcedTheme="dark" disableTransitionOnChange>
          <SiteNav />
          <main className="flex-1">{children}</main>
          <SiteFooter />
        </ThemeProvider>
      </body>
    </html>
  )
}

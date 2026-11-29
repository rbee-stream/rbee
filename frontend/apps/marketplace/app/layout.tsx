// rbee.stream: model catalog plus a manager for the user's own machines.
import type { Metadata } from 'next'
import type React from 'react'
// App CSS first (Tailwind JIT for app files), then @rbee/ui's pre-built tokens and fonts.
import './globals.css'
import '@rbee/ui/styles.css'
import { ThemeProvider } from '@/components/providers/ThemeProvider'
import { SiteFooter } from '@/components/site/SiteFooter'
import { SiteNav } from '@/components/site/SiteNav'

export const metadata: Metadata = {
  metadataBase: new URL('https://rbee.stream'),
  title: {
    default: 'rbee: run AI models on your own GPUs',
    template: '%s · rbee stream',
  },
  description:
    'Pick a model from HuggingFace or CivitAI and install it on the machines you already own. Your browser talks to them directly.',
}

export default function RootLayout({
  children,
}: Readonly<{
  children: React.ReactNode
}>) {
  return (
    <html lang="en" suppressHydrationWarning>
      <head>
        <link rel="icon" href="/favicon.svg" type="image/svg+xml" />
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

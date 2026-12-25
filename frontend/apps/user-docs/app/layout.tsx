import type { Metadata } from 'next'
import { ThemeProvider } from 'next-themes'
import { getPageMap } from 'nextra/page-map'
import { Layout } from 'nextra-theme-docs'
import './globals.css'
import 'nextra-theme-docs/style.css'
import { InstallCopyCounter } from '@/components/InstallCopyCounter'
import { Navigation } from '@/components/Navigation'
import { DOCS_URL, GITHUB_URL, SITE_URL } from '@/lib/site'

const DESCRIPTION =
  'How to install rbee stream, run language models on your own machines, and use them through one OpenAI-compatible API.'

export const metadata: Metadata = {
  metadataBase: new URL(DOCS_URL),
  title: {
    default: 'rbee stream Documentation',
    template: '%s – rbee stream Docs',
  },
  description: DESCRIPTION,
  authors: [{ name: 'Vince Liem', url: 'https://www.linkedin.com/in/vincepaulliem/' }],
  creator: 'rbee',
  publisher: 'rbee',
  icons: {
    icon: [
      { url: '/favicon.ico', sizes: 'any' },
      { url: '/favicon.svg', type: 'image/svg+xml' },
    ],
  },
  openGraph: {
    type: 'website',
    locale: 'en_US',
    url: DOCS_URL,
    title: 'rbee stream Documentation',
    description: DESCRIPTION,
    siteName: 'rbee stream Documentation',
  },
  twitter: {
    card: 'summary_large_image',
    title: 'rbee stream Documentation',
    description: DESCRIPTION,
  },
}

export default async function RootLayout({
  children,
}: Readonly<{
  children: React.ReactNode
}>) {
  const pageMap = await getPageMap('/')

  const footerContent = (
    <div style={{ display: 'flex', justifyContent: 'space-between', alignItems: 'center', width: '100%' }}>
      <span>{new Date().getFullYear()} © rbee. GPL-3.0-or-later.</span>
      <div style={{ display: 'flex', gap: '1rem' }}>
        <a href={GITHUB_URL} target="_blank" rel="noopener noreferrer">
          GitHub
        </a>
        <a href={SITE_URL} target="_blank" rel="noopener noreferrer">
          rbee.stream
        </a>
      </div>
    </div>
  )

  return (
    <html lang="en" suppressHydrationWarning>
      <head>
        {/* statsfor.app: cookieless visit counts. */}
        <script defer src="https://statsfor.app/t.js" data-site="st_dd6576d4148706c86e64" />
      </head>
      <body className="bg-background text-foreground">
        {/* Around the navigation too. That of Nextra, in its Layout, then does nothing. */}
        <ThemeProvider attribute="class" disableTransitionOnChange>
          <InstallCopyCounter />
          <Navigation />
          <main id="main">
            <Layout
              pageMap={pageMap}
              search={null}
              docsRepositoryBase={`${GITHUB_URL}/tree/development/frontend/apps/user-docs/app`}
              sidebar={{
                defaultMenuCollapseLevel: 1,
                toggleButton: true,
              }}
              footer={footerContent}
            >
              {children}
            </Layout>
          </main>
        </ThemeProvider>
      </body>
    </html>
  )
}

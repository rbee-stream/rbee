// Import order: globals.css (Tailwind + theme), then UI components, then App

import { ThemeProvider } from '@rbee/ui/providers'
import { QueryClient, QueryClientProvider } from '@tanstack/react-query'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import { TauriProvider } from './contexts/TauriContext'
import './globals.css'
import '@rbee/ui/styles.css'
import App from './App.tsx'

// Everything goes to the app itself, so it works without a network and an error does not go away by asking again.
const client = new QueryClient({
  defaultOptions: {
    queries: { retry: false, refetchOnWindowFocus: false, networkMode: 'always' },
    mutations: { networkMode: 'always' },
  },
})

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <QueryClientProvider client={client}>
      <TauriProvider>
        <ThemeProvider>
          <App />
        </ThemeProvider>
      </TauriProvider>
    </QueryClientProvider>
  </StrictMode>,
)

// Import order matches the hive page: app CSS first, then UI CSS
import { followKeeperTheme } from '@rbee/ui/utils/keeper-theme'
import { StrictMode } from 'react'
import { createRoot } from 'react-dom/client'
import './globals.css'
import '@rbee/ui/styles.css'
import App from './App.tsx'

// Before rendering, so that it listens when the keeper posts its theme on the frame's load event.
followKeeperTheme()

createRoot(document.getElementById('root')!).render(
  <StrictMode>
    <App />
  </StrictMode>,
)

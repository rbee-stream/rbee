// TEAM-352: Migrated to use @rbee/dev-utils for startup logging
// Old implementation: ~13 LOC of manual environment logging
// New implementation: 1 LOC using shared utility
// Reduction: 12 LOC

// Queen UI - Minimal interface for heartbeat monitoring

import { logStartupMode } from '@rbee/dev-utils'
import { receiveThemeChanges } from '@rbee/narration-bridge'
import { useEffect } from 'react'
import DashboardPage from './pages/DashboardPage'

// TEAM-352: Use shared startup logging
logStartupMode('QUEEN UI', import.meta.env.DEV, 7834)

function App() {
  // TEAM-375: Listen for theme changes from parent (Keeper)
  useEffect(() => {
    const cleanup = receiveThemeChanges()
    return cleanup
  }, [])

  return (
    <div className="min-h-screen bg-background text-foreground font-sans">
      <DashboardPage />
    </div>
  )
}

export default App

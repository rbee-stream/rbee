'use client'

import { trackInstallSelectionCopy } from '@/lib/analytics'

/** Counts copies of the install command from a server-rendered snippet. */
export function TrackInstallCopy({ children }: { children: React.ReactNode }) {
  return <div onCopy={trackInstallSelectionCopy}>{children}</div>
}

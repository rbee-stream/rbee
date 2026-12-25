'use client'

// Sends install_cmd_copy to statsfor.app when someone copies a command that runs the installer,
// with the code block's copy button or by selecting it. The event carries nothing but the page.
import { useEffect } from 'react'
import { SITE_URL } from '@/lib/site'

const INSTALLER = `${SITE_URL}/install`

function count() {
  ;(window as unknown as { statsfor?: (name: string) => void }).statsfor?.('install_cmd_copy')
}

export function InstallCopyCounter() {
  useEffect(() => {
    // Nextra's button writes to the clipboard directly, so it fires no `copy` event.
    const onClick = (event: MouseEvent) => {
      const button = (event.target as Element).closest?.('button[title="Copy code"]')
      if (button?.closest('.nextra-code')?.querySelector('pre')?.textContent?.includes(INSTALLER)) count()
    }
    const onCopy = () => {
      if (window.getSelection()?.toString().includes(INSTALLER)) count()
    }
    document.addEventListener('click', onClick, true)
    document.addEventListener('copy', onCopy)
    return () => {
      document.removeEventListener('click', onClick, true)
      document.removeEventListener('copy', onCopy)
    }
  }, [])
  return null
}

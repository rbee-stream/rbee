// The layout around the pages: titlebar, sidebar and log

import { MessageSquare } from 'lucide-react'
import { type ReactNode, useState } from 'react'
import { Panel, PanelGroup, PanelResizeHandle } from 'react-resizable-panels'
import { LogPanel } from '../log/LogPanel'
import { useLog } from '../log/useLog'
import { CustomTitlebar } from './CustomTitlebar'
import { ErrorBoundary } from './ErrorBoundary'
import { KeeperSidebar } from './KeeperSidebar'

export function Shell({ children }: { children: ReactNode }) {
  // Here, so that it also gets the lines while its panel is closed.
  const { log, clear } = useLog()
  const [showLog, setShowLog] = useState(true)

  return (
    <div className="h-screen w-screen flex flex-col overflow-hidden bg-background font-sans">
      {/* Titlebar - fixed height */}
      <CustomTitlebar />

      {/* Main content area - left sidebar + page content + right log panel */}
      <PanelGroup direction="horizontal" autoSaveId="keeper-layout" className="flex-1">
        {/* Left sidebar - navigation - resizable */}
        <Panel id="sidebar" defaultSize={20} minSize={15} maxSize={30} order={1}>
          <KeeperSidebar />
        </Panel>

        <PanelResizeHandle className="w-1 bg-transparent hover:bg-blue-500 transition-colors" />

        {/* Page content area - scrollable container - takes remaining space */}
        <Panel id="main" minSize={30} order={2}>
          <div className="relative h-full">
            <main className="h-full overflow-y-auto text-foreground">{children}</main>

            {!showLog && (
              <button
                type="button"
                onClick={() => setShowLog(true)}
                className="absolute top-4 right-4 p-2 rounded-lg text-primary-foreground hover:bg-primary/90 shadow-lg transition-colors"
                aria-label="Open log"
              >
                <MessageSquare className="h-5 w-5" />
              </button>
            )}
          </div>
        </Panel>

        {showLog && (
          <>
            <PanelResizeHandle className="w-1 bg-transparent hover:bg-blue-500 transition-colors" />

            {/* Right panel - log - resizable */}
            <Panel id="log" defaultSize={20} minSize={20} maxSize={40} order={3}>
              <ErrorBoundary fallbackMessage="The log can not be shown.">
                <LogPanel log={log} onClear={clear} onClose={() => setShowLog(false)} />
              </ErrorBoundary>
            </Panel>
          </>
        )}
      </PanelGroup>
    </div>
  )
}

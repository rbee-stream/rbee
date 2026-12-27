// The layout around the pages: titlebar, sidebar and log

import { Button } from '@rbee/ui/atoms'
import { MessageSquare } from 'lucide-react'
import { type ReactNode, useState } from 'react'
import { Group, Panel, Separator, useDefaultLayout } from 'react-resizable-panels'
import { useLocation } from 'react-router-dom'
import { LogPanel } from '../log/LogPanel'
import { useLog } from '../log/useLog'
import { CustomTitlebar } from './CustomTitlebar'
import { ErrorBoundary } from './ErrorBoundary'
import { KeeperSidebar } from './KeeperSidebar'

export function Shell({ children }: { children: ReactNode }) {
  // Here, so that it also gets the lines while its panel is closed.
  const { log, clear } = useLog()
  const { pathname } = useLocation()
  const [showLog, setShowLog] = useState(true)
  const layout = useDefaultLayout({
    id: 'keeper-layout',
    panelIds: showLog ? ['sidebar', 'main', 'log'] : ['sidebar', 'main'],
  })

  return (
    <div className="h-screen w-screen flex flex-col overflow-hidden bg-background font-sans">
      {/* Titlebar - fixed height */}
      <CustomTitlebar />

      {/* Main content area - left sidebar + page content + right log panel */}
      <Group defaultLayout={layout.defaultLayout} onLayoutChanged={layout.onLayoutChanged} className="flex-1">
        {/* Left sidebar - navigation - resizable */}
        <Panel id="sidebar" defaultSize="20%" minSize="15%" maxSize="30%">
          <ErrorBoundary fallbackMessage="The sidebar can not be shown.">
            <KeeperSidebar />
          </ErrorBoundary>
        </Panel>

        <Separator className="w-1 bg-transparent hover:bg-blue-500 transition-colors" />

        {/* Page content area - scrollable container - takes remaining space */}
        <Panel id="main" minSize="30%">
          <div className="relative h-full">
            <main className="h-full overflow-y-auto text-foreground">
              {/* By its key, so that another page works again. */}
              <ErrorBoundary key={pathname} fallbackMessage="This page can not be shown.">
                {children}
              </ErrorBoundary>
            </main>

            {!showLog && (
              <Button
                size="icon"
                onClick={() => setShowLog(true)}
                className="absolute top-4 right-4 shadow-lg"
                aria-label="Open log"
              >
                <MessageSquare className="size-5" />
              </Button>
            )}
          </div>
        </Panel>

        {showLog && (
          <>
            <Separator className="w-1 bg-transparent hover:bg-blue-500 transition-colors" />

            {/* Right panel - log - resizable */}
            <Panel id="log" defaultSize="20%" minSize="20%" maxSize="40%">
              <ErrorBoundary fallbackMessage="The log can not be shown.">
                <LogPanel log={log} onClear={clear} onClose={() => setShowLog(false)} />
              </ErrorBoundary>
            </Panel>
          </>
        )}
      </Group>
    </div>
  )
}

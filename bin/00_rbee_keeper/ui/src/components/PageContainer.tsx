import { ScrollArea } from '@rbee/ui/atoms'
import type { ReactNode } from 'react'

interface PageContainerProps {
  title: string
  description: string
  children: ReactNode
  /** Explained in small text below the page */
  helperText?: { title: string; description: string }[]
}

export function PageContainer({ title, description, children, helperText }: PageContainerProps) {
  return (
    <ScrollArea className="h-full">
      <div className="p-4">
        <div className="mb-6">
          <h1 className="text-3xl font-bold tracking-tight text-foreground font-serif">{title}</h1>
          <p className="text-muted-foreground mt-1">{description}</p>
        </div>
        <div className="space-y-4">{children}</div>
        {helperText && (
          <div className="mt-8 pt-6 border-t border-border/50 space-y-3">
            {helperText.map(({ title, description }) => (
              <p key={title} className="text-xs text-muted-foreground/70">
                <span className="font-medium text-muted-foreground">{title}</span> {description}
              </p>
            ))}
          </div>
        )}
      </div>
    </ScrollArea>
  )
}

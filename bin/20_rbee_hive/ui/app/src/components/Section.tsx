import { Card, CardContent, CardDescription, CardHeader, CardTitle } from '@rbee/ui/atoms'
import type { ReactNode } from 'react'

export function ErrorText({ error }: { error: Error | null }) {
  if (!error) return null
  return (
    <p role="alert" className="text-sm text-destructive break-words">
      {error.message}
    </p>
  )
}

/** A card with one list of the hive: loading, empty, or its rows. */
export function Section<Item>({
  title,
  description,
  list,
  empty,
  children,
  row,
}: {
  title: string
  description: string
  /** Undefined until the hive told it */
  list: Item[] | undefined
  empty: string
  /** Stands above the rows. */
  children?: ReactNode
  row: (item: Item) => ReactNode
}) {
  return (
    <Card role="region" aria-label={title}>
      <CardHeader>
        <CardTitle>{title}</CardTitle>
        <CardDescription>{description}</CardDescription>
      </CardHeader>
      <CardContent className="space-y-3">
        {children}
        {!list && <p className="text-sm text-muted-foreground">Loading…</p>}
        {list?.length === 0 && <p className="text-sm text-muted-foreground">{empty}</p>}
        {list && list.length > 0 && (
          <ul className="divide-y divide-border rounded-md border border-border">{list.map(row)}</ul>
        )}
      </CardContent>
    </Card>
  )
}

export function Row({
  title,
  detail,
  note,
  progress,
  error = null,
  children,
}: {
  title: string
  detail: string
  /** Shown whole, in lines of its own */
  note?: string | undefined
  progress?: string
  error?: Error | null
  /** The row's buttons. */
  children?: ReactNode
}) {
  return (
    <li className="space-y-1 p-3">
      <div className="flex items-center justify-between gap-3">
        <div className="min-w-0">
          <div className="truncate text-sm font-medium">{title}</div>
          <div className="truncate text-xs text-muted-foreground">{detail}</div>
        </div>
        {children && <div className="flex shrink-0 gap-2">{children}</div>}
      </div>
      {note && <p className="text-xs text-muted-foreground break-words">{note}</p>}
      {progress && <p className="truncate text-xs text-muted-foreground">{progress}</p>}
      <ErrorText error={error} />
    </li>
  )
}

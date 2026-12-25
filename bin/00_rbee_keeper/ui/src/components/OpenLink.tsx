import { useMutation } from '@tanstack/react-query'
import { ExternalLinkIcon } from 'lucide-react'
import { commands } from '@/generated/bindings'
import { unwrap } from '@/services/services'

/** Opens a website in the browser of the system. */
export function OpenLink({ url, title }: { url: string; title: string }) {
  const open = useMutation({ mutationFn: () => unwrap(commands.openUrl(url)) })
  return (
    <>
      <button
        type="button"
        onClick={() => open.mutate()}
        title={title}
        className="flex w-full items-center gap-3 px-3 py-2 rounded-md text-sm font-medium transition-colors text-foreground hover:bg-muted"
      >
        <ExternalLinkIcon className="w-4 h-4 flex-shrink-0" />
        <span className="truncate">{new URL(url).host}</span>
      </button>
      {open.error && (
        <p role="alert" className="px-3 text-xs text-destructive break-words">
          {open.error.message}
        </p>
      )}
    </>
  )
}

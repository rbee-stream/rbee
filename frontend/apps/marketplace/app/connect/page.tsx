import { HIVE_PORT } from '@rbee/client'
import type { Metadata } from 'next'
import { ConnectFlow } from '@/components/site/ConnectFlow'
import { pageMetadata } from '@/lib/seo'

export const metadata: Metadata = pageMetadata({
  title: 'Connect a machine',
  description:
    'Install rbee stream on a computer with a GPU and manage it from your browser. No account: the page talks to your machine directly.',
  path: '/connect',
  image: 'connect',
})

export default function ConnectPage() {
  return (
    <div className="mx-auto flex max-w-6xl flex-wrap items-start gap-12 px-4 pt-14 pb-24 sm:px-8">
      <div className="flex min-w-0 flex-[999_1_560px] flex-col gap-7">
        <div className="flex flex-col gap-2.5">
          <h1 className="text-4xl font-semibold tracking-[-0.025em]">Connect a machine</h1>
          <p className="text-[17px] leading-relaxed text-muted-foreground">
            Do this once per computer that has a GPU. Takes about two minutes.
          </p>
        </div>
        <ConnectFlow />
      </div>
      <aside className="flex min-w-0 flex-[1_1_300px] flex-col gap-4">
        <div className="flex flex-col gap-3 rounded-md border border-border bg-card p-5">
          <h2 className="text-[17px] font-semibold">What gets installed</h2>
          <p className="text-sm leading-relaxed text-muted-foreground">
            The <code className="font-mono text-foreground">rbee</code> command and{' '}
            <code className="font-mono text-foreground">rbee-hive</code>, a small background service that detects your
            GPUs and runs models. It listens on port {HIVE_PORT}.
          </p>
        </div>
        <div className="flex flex-col gap-3 rounded-md border border-border bg-card p-5">
          <h2 className="text-[17px] font-semibold">Where your machines are saved</h2>
          <p className="text-sm leading-relaxed text-muted-foreground">
            In this browser only. rbee.stream has no accounts and never sees your machines: the page talks to them
            directly.
          </p>
        </div>
        <div className="flex flex-col gap-2.5 rounded-md border border-border bg-muted p-5">
          <h2 className="text-[17px] font-semibold">Using Safari?</h2>
          <p className="text-sm leading-relaxed text-muted-foreground">
            Safari doesn’t let websites reach your own computer. Use Chrome, Edge or Firefox to manage machines from
            this site.
          </p>
        </div>
      </aside>
    </div>
  )
}

'use client'

import { UNAVAILABLE } from '@/lib/upstream'

export default function ModelsError({ error }: { error: Error & { digest?: string } }) {
  return (
    <div className="mx-auto flex max-w-2xl flex-col items-start gap-4 px-4 py-24">
      <h1 className="text-2xl font-semibold">Could not load this page</h1>
      <p role="alert" className="text-muted-foreground">
        {error.digest === UNAVAILABLE
          ? 'HuggingFace or CivitAI, where its data comes from, did not answer as it should. Try again in a minute.'
          : 'Something went wrong.'}
      </p>
      <button
        type="button"
        // Next's reset() only renders the failed answer again, without a new request.
        onClick={() => window.location.reload()}
        className="min-h-11 rounded border border-input px-4.5 hover:border-amber-400"
      >
        Try again
      </button>
    </div>
  )
}

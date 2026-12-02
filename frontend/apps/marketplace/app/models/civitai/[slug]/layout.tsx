// The section layout's canonical URL is the list page's. A model page sets its own, but a 404 here
// only gets layout metadata (Next ignores the page's generateMetadata after notFound()), so it
// would claim the list page as its canonical. Clear it at this level.
import type { Metadata } from 'next'

export const metadata: Metadata = { alternates: { canonical: null } }

export default function Layout({ children }: { children: React.ReactNode }) {
  return children
}

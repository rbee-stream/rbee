// The list page is a client component, so its metadata lives here. The [slug] pages set their own.
import type { Metadata } from 'next'
import { pageMetadata } from '@/lib/seo'

export const metadata: Metadata = pageMetadata({
  title: 'HuggingFace models',
  description:
    'Search HuggingFace text-generation models and filter them by what rbee stream workers can run, then install one on the GPUs in your own machines.',
  path: '/models/huggingface',
  keepTemplate: true,
  image: 'models',
})

export default function Layout({ children }: { children: React.ReactNode }) {
  return children
}

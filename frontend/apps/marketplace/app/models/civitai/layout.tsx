// The list page is a client component, so its metadata lives here. The [slug] pages set their own.
import type { Metadata } from 'next'
import { pageMetadata } from '@/lib/seo'

export const metadata: Metadata = pageMetadata({
  title: 'CivitAI models',
  description: 'Browse Stable Diffusion checkpoints from CivitAI that you can run on your own GPUs.',
  path: '/models/civitai',
  keepTemplate: true,
  image: 'model-image',
})

export default function Layout({ children }: { children: React.ReactNode }) {
  return children
}

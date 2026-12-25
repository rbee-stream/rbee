import type { Metadata } from 'next'
import { pageMetadata } from '@/lib/seo'

export const metadata: Metadata = pageMetadata({
  title: 'CivitAI models',
  description:
    'Browse the most downloaded Stable Diffusion checkpoints from CivitAI, with their versions, files and sample images.',
  path: '/models/civitai',
  keepTemplate: true,
  image: 'model-image',
})

export default function Layout({ children }: { children: React.ReactNode }) {
  return children
}

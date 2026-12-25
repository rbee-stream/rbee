import type { Metadata } from 'next'
import { pageMetadata } from '@/lib/seo'

export const metadata: Metadata = pageMetadata({
  title: 'HuggingFace models',
  description:
    'Search the models in GGUF format on HuggingFace, see which ones rbee stream can run, and install one on your own machines.',
  path: '/models/huggingface',
  keepTemplate: true,
  image: 'models',
})

export default function Layout({ children }: { children: React.ReactNode }) {
  return children
}

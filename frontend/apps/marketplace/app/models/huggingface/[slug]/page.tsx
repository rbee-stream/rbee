import type { Metadata } from 'next'
import { notFound } from 'next/navigation'
import { HFModelDetail } from '@/components/models/HFModelDetail'
import { InstallPanel } from '@/components/site/InstallPanel'
import { loadModel, loadModelPage } from '@/lib/huggingface'
import { huggingFaceModelPage } from '@/lib/pages'
import { notFoundMetadata, pageMetadata } from '@/lib/seo'
import { INCOMPLETE } from '@/lib/upstream'

interface Props {
  params: Promise<{ slug: string }>
}

export async function generateMetadata({ params }: Props): Promise<Metadata> {
  const model = await loadModel((await params).slug)
  return model ? pageMetadata(huggingFaceModelPage(model)) : notFoundMetadata('Model not found')
}

export default async function HuggingFaceModelDetailPage({ params }: Props) {
  const page = await loadModelPage((await params).slug)
  if (!page) notFound()
  const { model, readme, files, incomplete } = page

  return (
    <div className="mx-auto flex max-w-7xl flex-col gap-8 px-4 py-8 sm:px-8">
      {incomplete && <span hidden data-upstream={INCOMPLETE} />}
      <InstallPanel key={model.id} model={model} files={files} />
      <HFModelDetail
        model={{
          id: model.id,
          name: model.repo,
          author: model.author,
          downloads: model.downloads,
          likes: model.likes,
          tags: model.tags,
          pipeline_tag: model.task,
          library_name: model.library,
          sha: model.sha,
          createdAt: model.createdAt,
          lastModified: model.updatedAt,
          externalUrl: model.url,
          license: model.license,
          readmeMarkdown: readme,
        }}
      />
    </div>
  )
}

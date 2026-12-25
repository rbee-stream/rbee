import { HFModelDetail } from '@rbee/ui/marketplace'
import type { Metadata } from 'next'
import { notFound } from 'next/navigation'
import { InstallPanel } from '@/components/site/InstallPanel'
import { modelHref } from '@/lib/catalog'
import { fetchGgufFiles, fetchModel, fetchReadme, huggingFaceId } from '@/lib/huggingface'
import { notFoundMetadata, pageMetadata, snippet } from '@/lib/seo'
import { INCOMPLETE, isMissing } from '@/lib/upstream'

// Cache for 1 hour
export const revalidate = 3600

interface Props {
  params: Promise<{ slug: string }>
}

/** The model of a page, or null when there is none */
async function modelOf({ params }: Props) {
  const id = huggingFaceId((await params).slug)
  if (!id) return null
  return fetchModel(id).catch((error: unknown) => {
    if (isMissing(error)) return null
    throw error
  })
}

function runTitle(repo: string): string {
  const name = repo.replace(/[-_]GGUF$/i, '')
  const full = `Run ${name} locally`
  return full.length <= 60 ? full : `Run ${name}`
}

export async function generateMetadata(props: Props): Promise<Metadata> {
  const model = await modelOf(props)
  if (!model) return notFoundMetadata('Model not found')
  const { id, repo, author, downloads, tags } = model
  const gguf = tags.includes('gguf')
  return pageMetadata({
    // "Run X locally" is how people search for this; long repo names lose "-GGUF", then "locally".
    title: gguf ? runTitle(repo) : repo,
    description: snippet(
      `${repo} by ${author}, ${downloads.toLocaleString('en-US')} downloads on HuggingFace. ` +
        (gguf
          ? 'See its GGUF files, the memory each needs, and whether rbee stream can run it.'
          : 'Its model card and details.'),
    ),
    path: modelHref(id),
    image: gguf ? 'model-text' : 'models',
  })
}

export default async function HuggingFaceModelDetailPage(props: Props) {
  const model = await modelOf(props)
  if (!model) notFound()
  const [readme, files] = await Promise.all([
    fetchReadme(model.id),
    fetchGgufFiles(model.id).catch((error: unknown) => {
      console.error(`[HuggingFace] files of ${model.id}:`, error)
      return null
    }),
  ])

  return (
    <div className="mx-auto flex max-w-7xl flex-col gap-8 px-4 py-8 sm:px-8">
      {(files === null || readme === undefined) && <span hidden data-upstream={INCOMPLETE} />}
      <InstallPanel model={model} files={files} />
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
          ...(model.license && { cardData: { license: model.license } }),
          ...(readme && { readmeMarkdown: readme }),
        }}
      />
    </div>
  )
}

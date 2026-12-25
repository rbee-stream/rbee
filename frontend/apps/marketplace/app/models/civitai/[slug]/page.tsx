// TEAM-478: CivitAI model detail page - Enhanced with full API data
// Fetches raw CivitAI API data to show versions, all images, files, stats
// Uses CivitAIModelDetail template (3-column design with version selector)

import { CivitAIModelDetail } from '@rbee/ui/marketplace'
import { formatBytes } from '@rbee/ui/utils'
import type { Metadata } from 'next'
import { notFound } from 'next/navigation'
import { type CivitAIModel, type CivitAIVersion, civitaiId, fetchCivitAIModel, mainFile } from '@/lib/civitai'
import { CIVITAI_URL } from '@/lib/constants'
import { notFoundMetadata, pageMetadata, snippet } from '@/lib/seo'
import { isMissing } from '@/lib/upstream'

// Cache for 1 hour
export const revalidate = 3600

interface Props {
  params: Promise<{ slug: string }>
}

/** The model of a page, or null when there is none */
async function modelOf({ params }: Props): Promise<CivitAIModel | null> {
  const id = civitaiId((await params).slug)
  if (id === null) return null
  return fetchCivitAIModel(id).catch((error: unknown) => {
    if (isMissing(error)) return null
    throw error
  })
}

const imagesOf = (version: CivitAIVersion | undefined) =>
  version?.images?.map(({ url, nsfwLevel, width, height }) => ({ url, nsfw: nsfwLevel > 1, width, height })) ?? []

const filesOf = (version: CivitAIVersion | undefined) =>
  version?.files?.map(({ id, name, sizeKB, downloadUrl = '', primary = false }) => ({
    id,
    name,
    sizeKb: sizeKB,
    downloadUrl,
    primary,
  })) ?? []

export async function generateMetadata(props: Props): Promise<Metadata> {
  const model = await modelOf(props)
  if (!model) return notFoundMetadata('Model not found')
  // Built from the stats: creators' own descriptions are often promotion for their other models.
  const base = model.modelVersions?.[0]?.baseModel
  const downloads = model.stats?.downloadCount ?? 0
  return pageMetadata({
    title: `${model.name}: image model`,
    description: snippet(
      `${model.name}, ${base ? `a ${base} image model` : 'an image model'} with ` +
        `${downloads.toLocaleString('en-US')} downloads on CivitAI. See its versions, files and sample images.`,
    ),
    path: `/models/civitai/${model.id}`,
    // The share card is ours, not the model's first preview image, which may be NSFW.
    image: 'model-image',
  })
}

export default async function CivitAIModelDetailPage(props: Props) {
  const rawModel = await modelOf(props)
  if (!rawModel) notFound()
  const primaryVersion = rawModel.modelVersions?.[0]
  const primaryFile = mainFile(primaryVersion)

  const civitaiModelData = {
    id: String(rawModel.id),
    name: rawModel.name,
    description: rawModel.description || '',
    author: rawModel.creator?.username || 'Unknown',
    downloads: rawModel.stats?.downloadCount ?? 0,
    likes: rawModel.stats?.favoriteCount ?? 0,
    rating: rawModel.stats?.rating ?? 0,
    ...(rawModel.stats && {
      thumbsUpCount: rawModel.stats.thumbsUpCount,
      commentCount: rawModel.stats.commentCount,
    }),

    size: primaryFile?.sizeKB ? formatBytes(primaryFile.sizeKB * 1024) : 'Unknown',
    tags: rawModel.tags ?? [],
    type: rawModel.type,
    baseModel: primaryVersion?.baseModel || 'Unknown',
    version: primaryVersion?.name || 'Latest',
    images: imagesOf(primaryVersion),
    files: filesOf(primaryVersion),
    ...(primaryVersion?.trainedWords ? { trainedWords: primaryVersion.trainedWords } : {}),
    allowCommercialUse: rawModel.allowCommercialUse?.join(', ') || 'Unknown',
    externalUrl: `${CIVITAI_URL}/models/${rawModel.id}`,
    externalLabel: 'View on CivitAI',
    // TEAM-478: Pass all versions for version selector
    versions:
      rawModel.modelVersions?.map((version) => ({
        id: version.id,
        name: version.name,
        ...(version.baseModel ? { baseModel: version.baseModel } : {}),
        ...(version.description ? { description: version.description } : {}),
        createdAt: version.createdAt,
        updatedAt: version.updatedAt,
        ...(version.publishedAt ? { publishedAt: version.publishedAt } : {}),
        ...(version.trainedWords ? { trainedWords: version.trainedWords } : {}),
        images: imagesOf(version),
        files: filesOf(version),
        ...(version.downloadUrl ? { downloadUrl: version.downloadUrl } : {}),
        ...(version.stats ? { stats: version.stats } : {}),
      })) ?? [],
    ...(primaryVersion?.publishedAt ? { publishedAt: primaryVersion.publishedAt } : {}),
    ...(primaryVersion?.updatedAt ? { updatedAt: primaryVersion.updatedAt } : {}),
  }

  return (
    <div className="container mx-auto px-4 py-8 max-w-7xl">
      <CivitAIModelDetail model={civitaiModelData} />
    </div>
  )
}

// TEAM-478: CivitAI model detail page - Enhanced with full API data
// Fetches raw CivitAI API data to show versions, all images, files, stats
// Uses CivitAIModelDetail template (3-column design with version selector)

import type { Metadata } from 'next'
import { notFound } from 'next/navigation'
import { CivitAIModelDetail } from '@/components/models/CivitAIModelDetail'
import { type CivitAIVersion, loadCivitAIModel, mainFile } from '@/lib/civitai'
import { CIVITAI_URL } from '@/lib/constants'
import { formatBytes } from '@/lib/format'
import { civitAIModelPage } from '@/lib/pages'
import { notFoundMetadata, pageMetadata } from '@/lib/seo'

interface Props {
  params: Promise<{ slug: string }>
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

export async function generateMetadata({ params }: Props): Promise<Metadata> {
  const model = await loadCivitAIModel((await params).slug)
  return model ? pageMetadata(civitAIModelPage(model)) : notFoundMetadata('Model not found')
}

export default async function CivitAIModelDetailPage({ params }: Props) {
  const rawModel = await loadCivitAIModel((await params).slug)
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

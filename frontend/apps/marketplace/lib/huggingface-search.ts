// The search of the HuggingFace browser, as it stands in the address of the page.

export const SORTS = {
  downloads: 'Most downloaded',
  trending: 'Trending',
  likes: 'Most liked',
  updated: 'Recently updated',
  created: 'Newest',
} as const

/** Tags that authors give their models */
export const LANGUAGES = {
  en: 'English',
  zh: 'Chinese',
  fr: 'French',
  es: 'Spanish',
  de: 'German',
  ja: 'Japanese',
  ko: 'Korean',
  multilingual: 'Multilingual',
} as const

export type HuggingFaceSort = keyof typeof SORTS
export type Language = keyof typeof LANGUAGES

export interface HuggingFaceSearch {
  search: string
  sort: HuggingFaceSort
  /** A model must have all of them */
  languages: Language[]
}

export const EVERYTHING: HuggingFaceSearch = { search: '', sort: 'downloads', languages: [] }

/** What is not offered on the page is left out. */
export function readSearch(params: Pick<URLSearchParams, 'get'>): HuggingFaceSearch {
  const sort = params.get('sort') ?? ''
  const languages = params.get('languages')?.split(',') ?? []
  return {
    search: params.get('search') ?? '',
    sort: Object.hasOwn(SORTS, sort) ? (sort as HuggingFaceSort) : EVERYTHING.sort,
    languages: (Object.keys(LANGUAGES) as Language[]).filter((language) => languages.includes(language)),
  }
}

/** The query of the address, "" for everything */
export function writeSearch({ search, sort, languages }: HuggingFaceSearch): string {
  const params = new URLSearchParams()
  if (search) params.set('search', search)
  if (sort !== EVERYTHING.sort) params.set('sort', sort)
  if (languages.length > 0) params.set('languages', languages.join(','))
  return params.size > 0 ? `?${params}` : ''
}

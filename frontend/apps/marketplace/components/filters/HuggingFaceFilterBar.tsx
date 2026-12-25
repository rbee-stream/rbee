'use client'

import { useState } from 'react'
import {
  EVERYTHING,
  type HuggingFaceSearch,
  type HuggingFaceSort,
  LANGUAGES,
  type Language,
  SORTS,
  writeSearch,
} from '@/lib/huggingface-search'
import { FilterBar } from './FilterBar'
import { FilterMultiSelect } from './FilterMultiSelect'
import { FilterSearch } from './FilterSearch'

const options = (labels: Record<string, string>) => Object.entries(labels).map(([value, label]) => ({ value, label }))

export function HuggingFaceFilterBar({
  search,
  onChange,
}: {
  search: HuggingFaceSearch
  onChange: (search: HuggingFaceSearch) => void
}) {
  const [resets, setResets] = useState(0)
  const clear = () => {
    setResets(resets + 1)
    onChange(EVERYTHING)
  }
  return (
    <FilterBar
      filters={
        <>
          <FilterSearch
            // A new field after Clear, because the old one may still be waiting to send what was typed.
            key={resets}
            label="Search"
            value={search.search}
            onChange={(text) => onChange({ ...search, search: text })}
            placeholder="Search models..."
          />
          <FilterMultiSelect
            label="Languages"
            values={search.languages}
            onChange={(languages) => onChange({ ...search, languages: languages as Language[] })}
            options={options(LANGUAGES)}
            placeholder="Any"
          />
        </>
      }
      sort={search.sort}
      onSortChange={(sort) => onChange({ ...search, sort: sort as HuggingFaceSort })}
      sortOptions={options(SORTS)}
      hasActiveFilters={writeSearch(search) !== ''}
      onClearFilters={clear}
    />
  )
}

// TEAM-476: Search filter component with debounce
import { Input } from '@rbee/ui/atoms/Input'
import { Label } from '@rbee/ui/atoms/Label'
import { Search, X } from 'lucide-react'
import * as React from 'react'

export interface FilterSearchProps {
  label: string
  value: string
  onChange: (value: string) => void
  placeholder?: string
  debounceMs?: number
}

export function FilterSearch({
  label,
  value,
  onChange,
  placeholder = 'Search...',
  debounceMs = 300,
}: FilterSearchProps) {
  const [localValue, setLocalValue] = React.useState(value)
  const timer = React.useRef<ReturnType<typeof setTimeout> | undefined>(undefined)
  const sent = React.useRef(value)
  const latestOnChange = React.useRef(onChange)

  React.useEffect(() => {
    latestOnChange.current = onChange
  })
  React.useEffect(() => () => clearTimeout(timer.current), [])

  // Sync external changes. What was sent from here comes back as `value`, maybe after more was typed.
  React.useEffect(() => {
    if (value === sent.current) return
    clearTimeout(timer.current)
    sent.current = value
    setLocalValue(value)
  }, [value])

  const change = (text: string) => {
    setLocalValue(text)
    clearTimeout(timer.current)
    timer.current = setTimeout(() => {
      if (text === sent.current) return
      sent.current = text
      latestOnChange.current(text)
    }, debounceMs)
  }

  return (
    <div className="space-y-2">
      <Label className="text-sm font-medium">{label}</Label>
      <div className="relative">
        <Search className="absolute left-3 top-1/2 -translate-y-1/2 size-4 text-muted-foreground pointer-events-none" />
        <Input
          type="search"
          placeholder={placeholder}
          value={localValue}
          onChange={(e) => change(e.target.value)}
          className="pl-9 pr-9"
        />
        {localValue && (
          <button
            type="button"
            onClick={() => change('')}
            aria-label="Clear search"
            className="absolute right-3 top-1/2 -translate-y-1/2 text-muted-foreground hover:text-foreground"
          >
            <X className="size-4" />
          </button>
        )}
      </div>
    </div>
  )
}

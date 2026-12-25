// TEAM-476: Single-select dropdown filter component

import { Label } from '@rbee/ui/atoms/Label'
import { Select, SelectContent, SelectItem, SelectTrigger, SelectValue } from '@rbee/ui/atoms/Select'

export interface FilterOption {
  value: string
  label: string
}

export interface FilterDropdownProps {
  label: string
  value: string | undefined
  onChange: (value: string | undefined) => void
  options: FilterOption[]
}

/** The choice of no filter. Select does not take an empty value. */
const ANY = 'any'

export function FilterDropdown({ label, value, onChange, options }: FilterDropdownProps) {
  return (
    <div className="space-y-2">
      <Label className="text-sm font-medium">{label}</Label>
      <Select value={value || ANY} onValueChange={(val) => onChange(val === ANY ? undefined : val)}>
        <SelectTrigger className="w-full">
          <SelectValue />
        </SelectTrigger>
        <SelectContent>
          <SelectItem value={ANY}>Any</SelectItem>
          {options.map((option) => (
            <SelectItem key={option.value} value={option.value}>
              {option.label}
            </SelectItem>
          ))}
        </SelectContent>
      </Select>
    </div>
  )
}

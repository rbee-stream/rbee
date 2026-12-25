// TEAM-476: Multi-select filter component with checkboxes

import { Badge } from '@rbee/ui/atoms/Badge'
import { Button } from '@rbee/ui/atoms/Button'
import { Checkbox } from '@rbee/ui/atoms/Checkbox'
import { Label } from '@rbee/ui/atoms/Label'
import { Popover, PopoverContent, PopoverTrigger } from '@rbee/ui/atoms/Popover'
import { ChevronDown } from 'lucide-react'
import * as React from 'react'

/** Of the chosen values, the others are counted */
const MAX_SHOWN = 3

export interface MultiSelectOption {
  value: string
  label: string
}

export interface FilterMultiSelectProps {
  label: string
  values: string[]
  onChange: (values: string[]) => void
  options: MultiSelectOption[]
  placeholder: string
}

export function FilterMultiSelect({ label, values, onChange, options, placeholder }: FilterMultiSelectProps) {
  const [open, setOpen] = React.useState(false)

  const handleToggle = (value: string) => {
    const newValues = values.includes(value) ? values.filter((v) => v !== value) : [...values, value]
    onChange(newValues)
  }

  const selectedLabels = values.map((v) => options.find((o) => o.value === v)?.label || v)

  return (
    <div className="space-y-2">
      <Label className="text-sm font-medium">{label}</Label>
      <Popover open={open} onOpenChange={setOpen}>
        <PopoverTrigger asChild>
          <Button variant="outline" className="w-full justify-between font-normal">
            {values.length === 0 ? (
              <span className="text-muted-foreground">{placeholder}</span>
            ) : (
              <div className="flex items-center gap-1 flex-wrap">
                {selectedLabels.slice(0, MAX_SHOWN).map((label, i) => (
                  <Badge key={i} variant="secondary" className="text-xs">
                    {label}
                  </Badge>
                ))}
                {selectedLabels.length > MAX_SHOWN && (
                  <Badge variant="secondary" className="text-xs">
                    +{selectedLabels.length - MAX_SHOWN}
                  </Badge>
                )}
              </div>
            )}
            <ChevronDown className="size-4" />
          </Button>
        </PopoverTrigger>
        <PopoverContent className="w-[300px] p-3" align="start">
          <div className="space-y-2 max-h-[300px] overflow-y-auto">
            {options.map((option) => (
              <div key={option.value} className="flex items-center space-x-2">
                <Checkbox
                  id={`${label}-${option.value}`}
                  checked={values.includes(option.value)}
                  onCheckedChange={() => handleToggle(option.value)}
                />
                <label
                  htmlFor={`${label}-${option.value}`}
                  className="text-sm font-normal leading-none peer-disabled:cursor-not-allowed peer-disabled:opacity-70 cursor-pointer flex-1"
                >
                  {option.label}
                </label>
              </div>
            ))}
          </div>
        </PopoverContent>
      </Popover>
    </div>
  )
}

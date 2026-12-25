import { BeeMark } from '@rbee/ui/icons'
import { cn } from '@rbee/ui/utils'

export interface BrandMarkProps {
  /** Size variant */
  size?: 'sm' | 'md' | 'lg' | 'xl'
  /** Additional CSS classes */
  className?: string
}

const sizeMap = {
  sm: 20,
  md: 24,
  lg: 32,
  xl: 48,
}

export function BrandMark({ size = 'md', className, ...rest }: BrandMarkProps) {
  const pixels = sizeMap[size]
  const alt = 'rbee stream orchestration platform'

  return <BeeMark size={pixels} aria-label={alt} className={cn('rounded-sm', className)} {...rest} />
}

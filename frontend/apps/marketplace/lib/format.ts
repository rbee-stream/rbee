const UNITS = ['B', 'KB', 'MB', 'GB', 'TB']

/** "398 MB", "4.92 GB", "24.6 GB": in steps of 1000, as HuggingFace and the page of the hive count */
export function formatBytes(bytes: number): string {
  let value = bytes
  let unit = 0
  while (value >= 1000 && unit < UNITS.length - 1) {
    value /= 1000
    unit += 1
  }
  const digits = unit < 3 ? 0 : value < 10 ? 2 : 1
  return `${value.toFixed(digits)} ${UNITS[unit]}`
}

/** "12", "3.4K", "1.2M" */
export function formatNumber(count: number): string {
  if (count >= 1_000_000) return `${(count / 1_000_000).toFixed(1)}M`
  if (count >= 1000) return `${(count / 1000).toFixed(1)}K`
  return String(count)
}

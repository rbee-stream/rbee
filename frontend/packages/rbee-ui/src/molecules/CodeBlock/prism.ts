/** The names of languages that Prism knows under another name. One that it does not know at all shows as plain text. */
const NAMES = new Map([
  ['typescript', 'tsx'],
  ['ts', 'tsx'],
  ['javascript', 'jsx'],
  ['js', 'jsx'],
  ['rs', 'rust'],
])

export function resolveLang(language = 'text'): string {
  const name = language.toLowerCase()
  return NAMES.get(name) ?? name
}

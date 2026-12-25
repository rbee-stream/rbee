# Shared packages

- `@rbee/ui` (`rbee-ui`): the controls and the theme of the desktop app, the queen and hive pages, the site and the docs
- `@rbee/client` (`client`): the TypeScript client for rbee-hive and queen-rbee, with the types and constants that
  `crates/contract` generates
- `@repo/tailwind-config`: the Tailwind theme, imported by the style sheet of `@rbee/ui`
- `@repo/vite-config`: the Vite and Vitest settings of the desktop app, the queen page and the hive page
- `@repo/typescript-config`: the TypeScript settings that each app and package extends
- `@rbee/env-config`: the addresses of the sites, only for the private apps `commercial` and `admin`

From the root: `pnpm turbo run build test typecheck` builds and checks all of it, `pnpm check:web` finds what no app uses,
`pnpm format-and-lint` runs Biome.

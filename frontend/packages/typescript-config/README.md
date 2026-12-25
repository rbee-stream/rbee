# @repo/typescript-config

The TypeScript settings that each app and package extends, from strict `base.json`:

- `vite.json`: `tsconfig.node.json` of the Vite pages
- `react-app.json`: the desktop app, the queen page and the hive page
- `library.json`: `@rbee/env-config`
- `library-react.json`: `@rbee/ui` and `@rbee/client`
- `cloudflare-pages.json`: the sites, on top of `nextjs.json`

```json
{ "extends": "@repo/typescript-config/library.json", "include": ["src"] }
```

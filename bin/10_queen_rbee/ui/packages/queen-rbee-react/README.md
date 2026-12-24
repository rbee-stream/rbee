# @rbee/queen-rbee-react

React hook and types for the queen's web page.

```tsx
import { useHeartbeat } from '@rbee/queen-rbee-react'

const { data, connected, loading, error } = useHeartbeat()
```

`useHeartbeat(baseUrl)` follows `GET /v1/heartbeats/stream` of the queen (default `http://localhost:7833`) and
returns the workers and hives that are online. The types come from `@rbee/queen-rbee-sdk`.

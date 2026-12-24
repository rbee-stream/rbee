// TEAM-291: React hooks for rbee WASM SDK
// TEAM-377: React Query removed - use @rbee/ui/providers instead

// TEAM-377: React Query REMOVED
// DO NOT re-export React Query - import from @rbee/ui/providers:
//   import { QueryProvider } from '@rbee/ui/providers'
// This ensures consistent configuration across all apps

// TEAM-291: Re-export types from @rbee/queen-rbee-sdk for convenience
// TEAM-295: Fixed import to use @rbee/queen-rbee-sdk instead of @rbee/sdk
// TEAM-381: Re-export ALL types so UI apps only need @rbee/queen-rbee-react dependency
export type {
  HeartbeatMonitor,
  HeartbeatSnapshot,
  HiveInfo,
  HiveTelemetry,
  OperationBuilder,
  // TEAM-381: Auto-generated types from Rust contract crates
  ProcessStats,
  QueenClient,
  QueenHeartbeat,
} from '@rbee/queen-rbee-sdk'
// TEAM-381: Export all types from useHeartbeat (single source of truth)
export type { HeartbeatData, HiveData, UseHeartbeatResult } from './hooks/useHeartbeat'
export { useHeartbeat } from './hooks/useHeartbeat'

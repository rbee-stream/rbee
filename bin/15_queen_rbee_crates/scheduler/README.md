# queen-rbee-scheduler

**Category:** Orchestration  
**Pattern:** Strategy Pattern (pluggable scheduler implementations)  
**Status:** Simple scheduler

---

## Overview

Inference scheduler for queen-rbee. Decides which worker should handle an inference request.

### Implementation

**SimpleScheduler** - Least-busy worker:
- Find online workers serving the requested model
- Take the one with the fewest requests in flight

---

## Usage

```rust
let http = rbee_jobs::JobClient::http();
let scheduler = SimpleScheduler::new(registry, http);

// Find a worker
let scheduled = scheduler.schedule(&request).await?;

// Start the inference on it. The worker counts as busy while the guard lives.
let (mut job, _in_flight) = scheduler.start(scheduled, request).await?;
while let Some(event) = job.next().await? {
    // JobEvent::Token { text }, ...
}
```

`schedule` fails with a `JobError`: `not_found` when no worker serves the model, `invalid_request` when
workers serve several files of the repository that was asked for.

---

## Testing

```bash
cargo test -p queen-rbee-scheduler
```

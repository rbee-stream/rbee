# queen-rbee-inference-scheduler

**Category:** Orchestration  
**Pattern:** Strategy Pattern (pluggable scheduler implementations)  
**Status:** Simple scheduler

---

## Overview

Inference scheduler for queen-rbee. Decides which worker should handle an inference request.

### Implementation

**SimpleScheduler** - First available worker:
- Find workers serving requested model
- Filter by online + available status
- Return first match (no load balancing)

---

## Usage

```rust
use queen_rbee_inference_scheduler::{SimpleScheduler, InferenceRequest};
use queen_rbee_worker_registry::WorkerRegistry;
use std::sync::Arc;

let registry = Arc::new(WorkerRegistry::new());
let scheduler = SimpleScheduler::new(registry);

let request = InferenceRequest {
    job_id: "job-123".to_string(),
    model: "meta-llama/Llama-3-8b".to_string(),
    prompt: "Hello!".to_string(),
    max_tokens: 20,
    temperature: 0.7,
    top_p: None,
    top_k: None,
};

// Schedule (find worker)
let result = scheduler.schedule(request.clone()).await?;
println!("Selected worker: {}", result.worker_id);

// Execute (run inference and stream)
scheduler.execute_inference(result, request, |line| {
    println!("{}", line);
    Ok(())
}).await?;
```

---

## API

### InferenceScheduler Trait

```rust
#[async_trait]
pub trait InferenceScheduler: Send + Sync {
    async fn schedule(
        &self,
        request: InferenceRequest
    ) -> Result<ScheduleResult, SchedulerError>;
}
```

### Types

**InferenceRequest:**
- `job_id` - Job ID for tracking
- `model` - Model to use
- `prompt` - Prompt text
- `max_tokens` - Maximum tokens to generate
- `temperature` - Sampling temperature
- `top_p` - Nucleus sampling (optional)
- `top_k` - Top-k sampling (optional)

**ScheduleResult:**
- `worker_id` - Selected worker ID
- `worker_url` - Worker base URL
- `worker_port` - Worker port
- `model` - Model being served
- `device` - Device worker is using

**SchedulerError:**
- `NoWorkersAvailable` - No workers for model
- `WorkerCommunicationFailed` - HTTP error
- `WorkerError` - Worker returned error
- `ParseError` - Failed to parse response
- `StreamConnectionFailed` - SSE connection failed
- `StreamReadError` - Error reading stream

---

## Testing

```bash
cargo test -p queen-rbee-inference-scheduler
```

---

## Dependencies

- `queen-rbee-worker-registry` - Worker tracking
- `observability-narration-core` - Logging
- `reqwest` - HTTP client
- `futures` - Async streaming

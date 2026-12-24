use anyhow::{anyhow, Result};
use job_server::JobRegistry;
use observability_narration_core::sse_sink;
use rbee_contract::{InferRequest, JobAccepted, Sampling, WorkerRequest};
use std::sync::Arc;

use crate::backend::request_queue::{GenerationRequest, RequestQueue, TokenResponse};
use crate::common::SamplingConfig;

/// State required for job routing and execution
#[derive(Clone)]
pub struct JobState {
    pub registry: Arc<JobRegistry<TokenResponse>>,
    pub queue: Arc<RequestQueue>,
}

/// Create a new job and store its payload
///
/// Mirrors Hive pattern
/// Called by HTTP layer to create jobs.
pub async fn create_job(state: JobState, payload: serde_json::Value) -> Result<JobAccepted> {
    // Parse operation from JSON
    let WorkerRequest::Infer(request) =
        serde_json::from_value(payload).map_err(|e| anyhow!("Failed to parse operation: {}", e))?;
    execute_infer(state, request).await
}

/// Execute inference operation
async fn execute_infer(
    state: JobState,
    request: InferRequest,
) -> Result<JobAccepted> {
    // Create job in registry
    let job_id = state.registry.create_job();

    // Create SSE channel for narration (job status updates)
    sse_sink::create_job_channel(job_id.clone(), 1000);

    // Create token channel for inference output
    let (response_tx, response_rx) = tokio::sync::mpsc::unbounded_channel();
    state.registry.set_token_receiver(&job_id, response_rx);

    // Create generation request
    let generation_request = GenerationRequest {
        request_id: job_id.clone(),
        input: request.input,
        config: sampling_config(request.sampling),
        response_tx,
    };

    // Add to queue
    state
        .queue
        .add_request(generation_request)
        .map_err(|e| anyhow!("Failed to queue request: {}", e))?;

    Ok(JobAccepted::new(job_id))
}

/// The only place that gives a default to what a request leaves out
fn sampling_config(sampling: Sampling) -> SamplingConfig {
    SamplingConfig {
        temperature: sampling.temperature.unwrap_or(1.0),
        top_p: sampling.top_p.unwrap_or(0.9),
        top_k: sampling.top_k.unwrap_or(50),
        repetition_penalty: sampling.repetition_penalty.unwrap_or(1.0),
        repeat_last_n: 64,
        min_p: 0.0,
        stop_sequences: vec![],
        stop_strings: sampling.stop,
        seed: sampling.seed.unwrap_or_else(random_seed),
        max_tokens: sampling.max_tokens.unwrap_or(512),
    }
}

/// A fresh random seed (std's hasher keys are randomly initialised per instance)
fn random_seed() -> u64 {
    use std::hash::{BuildHasher, Hasher};
    std::collections::hash_map::RandomState::new().build_hasher().finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_fill_only_what_was_left_out() {
        let config = sampling_config(Sampling::default());
        assert_eq!((config.max_tokens, config.temperature), (512, 1.0));
        assert_eq!((config.top_p, config.top_k, config.repetition_penalty), (0.9, 50, 1.0));

        let asked = Sampling { max_tokens: Some(3), temperature: Some(0.0), seed: Some(7), ..Default::default() };
        let config = sampling_config(asked);
        assert_eq!((config.max_tokens, config.temperature, config.seed), (3, 0.0, 7));
    }
}

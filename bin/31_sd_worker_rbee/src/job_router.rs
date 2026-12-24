// Job routing for SD worker

use anyhow::{anyhow, Result};
use std::sync::Arc;

use crate::backend::request_queue::{GenerationResponse, RequestQueue};
use crate::parked::job_registry::JobRegistry;
use crate::parked::requests::ImageOperation;

/// State required for job routing and execution
///
/// Matches LLM worker pattern
#[derive(Clone)]
pub struct JobState {
    pub registry: Arc<JobRegistry<GenerationResponse>>,
    pub queue: RequestQueue,
}

// JobResponse is shared across all handlers
pub use crate::jobs::JobResponse;

/// Create a new job and store its payload
///
/// Mirrors LLM worker pattern exactly
/// Called by HTTP layer to create jobs.
pub async fn create_job(state: JobState, payload: serde_json::Value) -> Result<JobResponse> {
    // Parse operation from JSON
    let operation: ImageOperation =
        serde_json::from_value(payload).map_err(|e| anyhow!("Failed to parse operation: {e}"))?;

    // Route to appropriate handler handlers in jobs/ folder)
    // Pass state by reference (handlers don't need ownership)
    match operation {
        ImageOperation::ImageGeneration(req) => crate::jobs::image_generation::execute(&state, req),
        ImageOperation::ImageTransform(req) => crate::jobs::image_transform::execute(&state, req),
        ImageOperation::ImageInpaint(req) => crate::jobs::image_inpaint::execute(&state, req),
    }
}

// All job handlers moved to jobs/ folder
// - jobs/image_generation.rs
// - jobs/image_transform.rs
// - jobs/image_inpaint.rs

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::request_queue::GenerationRequest;
    use serde_json::json;
    use tokio::sync::mpsc::UnboundedReceiver;

    fn state() -> (JobState, UnboundedReceiver<GenerationRequest>) {
        let (queue, requests) = RequestQueue::new();
        (JobState { registry: Arc::new(JobRegistry::new()), queue }, requests)
    }

    #[tokio::test]
    async fn image_generation_is_queued_and_its_responses_can_be_taken_once() {
        let (state, mut requests) = state();
        let payload = json!({
            "operation": "image_generation", "hive_id": "localhost", "model": "sd", "prompt": "a cat",
            "loras": [{"path": "/loras/a.safetensors"}],
        });

        let job = create_job(state.clone(), payload).await.unwrap();

        assert!(job.job_id.starts_with("job-"));
        assert_eq!(job.sse_url, format!("/v1/jobs/{}/stream", job.job_id));
        let request = requests.try_recv().unwrap();
        assert_eq!(request.request_id, job.job_id);
        assert_eq!((request.config.steps, request.config.width, request.config.height), (20, 512, 512));
        assert!((request.config.loras[0].strength - 1.0).abs() < f64::EPSILON);

        request.response_tx.send(GenerationResponse::Progress { step: 1, total: 20 }).unwrap();
        let mut responses = state.registry.take_token_receiver(&job.job_id).unwrap();
        assert!(matches!(
            responses.try_recv(),
            Ok(GenerationResponse::Progress { step: 1, total: 20 })
        ));
        assert!(state.registry.take_token_receiver(&job.job_id).is_none());
    }

    #[tokio::test]
    async fn an_operation_that_is_not_about_images_is_refused() {
        let (state, mut requests) = state();
        let payload = json!({"operation": "model_list", "hive_id": "localhost"});

        assert!(create_job(state, payload).await.is_err());
        assert!(requests.try_recv().is_err());
    }
}

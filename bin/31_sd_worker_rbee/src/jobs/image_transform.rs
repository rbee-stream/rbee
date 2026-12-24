// Image transform job handler (img2img)

use anyhow::{anyhow, Context, Result};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use image::GenericImageView;

use crate::backend::request_queue::GenerationRequest;
use crate::backend::sampling::SamplingConfig;
use crate::job_router::JobState;
use crate::jobs::JobResponse;
use crate::parked::requests::ImageTransformRequest;

/// Execute image transform operation (img2img)
///
/// Instrumented for tracing - automatically logs function entry/exit
/// Full implementation with VAE encoding and noise addition
/// Takes `state` by reference (`clippy::needless_pass_by_value`)
#[tracing::instrument(skip(state), fields(job_id))]
pub fn execute(state: &JobState, req: ImageTransformRequest) -> Result<JobResponse> {
    // 1. Decode base64 input image
    // Using .context() preserves full error chain
    let input_image_bytes =
        STANDARD.decode(&req.input_image).context("Failed to decode base64 input image")?;
    let input_image =
        image::load_from_memory(&input_image_bytes).context("Failed to load image from memory")?;

    // 2. Get image dimensions for config
    let (img_width, img_height) = input_image.dimensions();

    // 3. Create sampling config
    let config = SamplingConfig {
        prompt: req.prompt,
        negative_prompt: req.negative_prompt,
        steps: req.steps,
        guidance_scale: req.guidance_scale,
        seed: req.seed,
        width: img_width as usize,
        height: img_height as usize,
        sampler: crate::backend::schedulers::SamplerType::default(), // Use default sampler (Euler)
        schedule: crate::backend::schedulers::NoiseSchedule::default(), // Use default schedule (Simple)
        loras: req
            .loras
            .iter()
            .map(|l| crate::backend::lora::LoRAConfig {
                path: l.path.clone(),
                strength: f64::from(l.strength),
            })
            .collect(), // LoRA support wired up!
    };

    // 4. Create job and SSE sink
    let job_id = uuid::Uuid::new_v4().to_string();
    tracing::Span::current().record("job_id", &job_id);
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();

    state.registry.set_token_receiver(&job_id, rx);

    // 5. Submit to generation queue
    let request = GenerationRequest {
        request_id: job_id.clone(),
        config,
        input_image: Some(input_image), // Enable img2img
        mask: None, // No mask for img2img
        strength: req.strength, // From request (has default)
        response_tx: tx,
    };

    state.queue.add_request(request).map_err(|e| anyhow!("Failed to queue request: {e}"))?;

    Ok(JobResponse { job_id: job_id.clone(), sse_url: format!("/v1/jobs/{job_id}/stream") })
}

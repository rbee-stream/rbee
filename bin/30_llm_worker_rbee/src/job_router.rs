use crate::backend::request_queue::RequestQueue;
use crate::common::SamplingConfig;
use rbee_contract::{JobError, Sampling, WorkerRequest};
use rbee_jobs::{Jobs, Policy};

/// Start the job for a request
pub fn accept(jobs: &Jobs, queue: &RequestQueue, request: WorkerRequest) -> Result<String, JobError> {
    let WorkerRequest::Infer(request) = request;
    let queue = queue.clone();
    let config = sampling_config(request.sampling);
    jobs.start(Policy::WhileWatched, move |ctx| async move { queue.generate(request.input, config, ctx).await })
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

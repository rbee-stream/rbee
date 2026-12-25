//! How the next token is chosen

use candle_transformers::generation::{LogitsProcessor, Sampling as Choice};
use rbee_contract::{
    ErrorCode, JobError, Sampling, DEFAULT_MAX_TOKENS, DEFAULT_TEMPERATURE, DEFAULT_TOP_K, DEFAULT_TOP_P,
};

/// The [`Sampling`] of a request, with all values
#[derive(Debug, Clone, PartialEq)]
pub struct SamplingConfig {
    /// 0 always takes the most likely token.
    pub temperature: f32,
    /// Only the most likely tokens that together have this probability, 1 for all
    pub top_p: f32,
    /// Only so many of the most likely tokens, 0 for all
    pub top_k: u32,
    /// Above 1 makes the last tokens less likely.
    pub repetition_penalty: f32,
    pub stop: Vec<String>,
    pub seed: u64,
    pub max_tokens: u32,
}

impl SamplingConfig {
    /// The only place that gives a default to what a request leaves out, and that refuses a value
    pub fn resolve(sampling: Sampling) -> Result<Self, JobError> {
        let config = Self {
            temperature: sampling.temperature.unwrap_or(DEFAULT_TEMPERATURE),
            top_p: sampling.top_p.unwrap_or(DEFAULT_TOP_P),
            top_k: sampling.top_k.unwrap_or(DEFAULT_TOP_K),
            repetition_penalty: sampling.repetition_penalty.unwrap_or(1.0),
            stop: sampling.stop,
            seed: sampling.seed.unwrap_or_else(random_seed),
            max_tokens: sampling.max_tokens.unwrap_or(DEFAULT_MAX_TOKENS),
        };
        let limits = [
            ((0.0..=2.0).contains(&config.temperature), "temperature must be from 0 to 2"),
            (config.top_p > 0.0 && config.top_p <= 1.0, "top_p must be above 0 and at most 1"),
            // Far outside of this the penalty makes numbers that are too large.
            ((0.01..=100.0).contains(&config.repetition_penalty), "repetition_penalty must be from 0.01 to 100"),
            (config.max_tokens > 0, "max_tokens must be at least 1"),
        ];
        match limits.into_iter().find(|(fits, _)| !fits) {
            Some((_, limit)) => Err(JobError::new(ErrorCode::InvalidRequest, limit)),
            None => Ok(config),
        }
    }

    pub(crate) fn logits_processor(&self) -> LogitsProcessor {
        let (temperature, k, p) = (f64::from(self.temperature), self.top_k as usize, f64::from(self.top_p));
        // Less than this makes numbers that are too large, and would choose the same.
        let choice = if temperature < 1e-7 {
            Choice::ArgMax
        } else {
            match (k, p < 1.0) {
                (0, false) => Choice::All { temperature },
                (0, true) => Choice::TopP { p, temperature },
                (_, false) => Choice::TopK { k, temperature },
                (_, true) => Choice::TopKThenTopP { k, p, temperature },
            }
        };
        LogitsProcessor::from_sampling(self.seed, choice)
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
        let config = SamplingConfig::resolve(Sampling::default()).unwrap();
        assert_eq!((config.max_tokens, config.temperature), (512, 0.7));
        assert_eq!((config.top_p, config.top_k, config.repetition_penalty), (0.9, 50, 1.0));

        let asked = Sampling {
            max_tokens: Some(3),
            temperature: Some(0.0),
            top_p: Some(1.0),
            top_k: Some(0),
            repetition_penalty: Some(1.5),
            seed: Some(7),
            stop: vec!["a".into()],
        };
        let expected = SamplingConfig {
            max_tokens: 3,
            temperature: 0.0,
            top_p: 1.0,
            top_k: 0,
            repetition_penalty: 1.5,
            seed: 7,
            stop: vec!["a".into()],
        };
        assert_eq!(SamplingConfig::resolve(asked), Ok(expected));
    }

    #[test]
    fn a_value_out_of_range_is_refused_by_name() {
        let refused = |sampling, name: &str| {
            let error = SamplingConfig::resolve(sampling).unwrap_err();
            assert_eq!(error.code, ErrorCode::InvalidRequest);
            assert!(error.message.starts_with(name), "{error}");
        };
        for temperature in [-0.1, 2.1, f32::NAN, f32::INFINITY] {
            refused(Sampling { temperature: Some(temperature), ..Default::default() }, "temperature ");
        }
        for top_p in [-0.5, 0.0, 1.1, f32::NAN] {
            refused(Sampling { top_p: Some(top_p), ..Default::default() }, "top_p ");
        }
        for penalty in [-1.0, 0.0, 1e-38, 101.0, f32::NAN, f32::INFINITY] {
            refused(Sampling { repetition_penalty: Some(penalty), ..Default::default() }, "repetition_penalty ");
        }
        refused(Sampling { max_tokens: Some(0), ..Default::default() }, "max_tokens ");

        let largest = Sampling { temperature: Some(2.0), top_p: Some(1.0), max_tokens: Some(1), ..Default::default() };
        assert!(SamplingConfig::resolve(largest).is_ok());
    }
}

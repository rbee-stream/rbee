//! Answers with a model that Candle runs

pub mod generate;
pub mod gguf;
pub mod gguf_tokenizer;
mod inference;
pub mod model;
pub mod text;

pub use inference::CandleInferenceBackend;

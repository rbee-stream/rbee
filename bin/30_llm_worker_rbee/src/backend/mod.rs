//! Answers with a model that Candle runs

pub mod chat_template;
pub mod generate;
pub mod gguf;
pub mod gguf_tokenizer;
mod inference;
pub mod model;
mod sampling;

pub use inference::CandleInferenceBackend;

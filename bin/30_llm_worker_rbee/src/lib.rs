//! The LLM worker: loads one model, on the CPU, CUDA, Metal or ROCm, and answers for it over HTTP.

pub mod backend;
pub mod device;
pub mod engine;
pub mod http;
pub mod run;
pub mod sampling;

pub use run::{run, run_with, serve, Args};

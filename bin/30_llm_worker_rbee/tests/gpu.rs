//! The GPU against the CPU, with tiny random weights. Run it on a machine that has one:
//! `cargo test -p llm-worker-rbee --no-default-features --features cuda --test gpu -- --ignored`
#![cfg(any(feature = "cuda", feature = "metal"))]

mod common;

use candle_core::quantized::GgmlDType;
use candle_core::Device;
use common::{distance, logits, tokens, Tiny};
use llm_worker_rbee::backend::model::DEFAULT_CONTEXT;
use llm_worker_rbee::device;
use rbee_contract::{Backend, SUPPORTED_ARCHITECTURES};

/// Of the largest logit. The CPU also rounds what it multiplies with quantized weights, which alone makes up to 0.04.
const TOLERANCE: f32 = 0.1;

#[test]
#[ignore = "needs a GPU"]
fn a_gpu_gives_the_logits_of_the_cpu() {
    let backend = if cfg!(feature = "cuda") { Backend::Cuda } else { Backend::Metal };
    let gpu = device::open(backend, 0).expect("no GPU");
    for architecture in SUPPORTED_ARCHITECTURES {
        for weights in [GgmlDType::F32, GgmlDType::Q4K, GgmlDType::Q5_0, GgmlDType::Q6K] {
            let tiny = Tiny { width: 256, weights, ..Tiny::new(architecture) };
            let mut on_gpu = tiny.load(&gpu, DEFAULT_CONTEXT).unwrap();
            let mut on_cpu = tiny.load(&Device::Cpu, DEFAULT_CONTEXT).unwrap();
            // One token, some more, more than the kernels take one by one, and more than a chunk
            for length in [1, 5, 32, 100] {
                let tokens = tokens(length);
                let (gpu, cpu) = (logits(&mut on_gpu, &tokens, 64), logits(&mut on_cpu, &tokens, 64));
                let largest = distance(&cpu, &vec![0.; cpu.len()]);
                let distance = distance(&gpu, &cpu);
                assert!(
                    distance < TOLERANCE * largest,
                    "{architecture} {weights:?}, {length} tokens: {distance} of {largest}"
                );
            }
        }
    }
}

//! The device a worker computes on

use anyhow::{ensure, Result};
use candle_core::Device;
use rbee_contract::Backend;

#[cfg(any(
    all(feature = "cpu", any(feature = "cuda", feature = "metal", feature = "rocm")),
    all(feature = "cuda", any(feature = "metal", feature = "rocm")),
    all(feature = "metal", feature = "rocm"),
))]
compile_error!("A worker is built for one backend: use --no-default-features --features <cpu|cuda|metal|rocm>");

/// Open device number `index` of `backend`. Fails when this program was not built for that backend.
pub fn open(backend: Backend, index: usize) -> Result<Device> {
    match backend {
        Backend::Cpu => {
            ensure!(index == 0, "The CPU is device 0; there is no CPU device {index}");
            Ok(Device::Cpu)
        }
        Backend::Cuda => {
            // Candle's own CUDA kernels for quantized weights (for prompts longer than 8 tokens) give wrong results for
            // some GGUF quantizations: with Qwen2.5 Q4_K_M (Q5_0/Q4_K/Q6_K tensors) the first token is right and every
            // later one is garbage, in upstream Candle 0.9.2 too. To dequantize and multiply is right.
            #[cfg(feature = "cuda")]
            candle_core::quantized::cuda::set_force_dmmv(true);
            Ok(Device::new_cuda(index)?)
        }
        Backend::Metal => Ok(Device::new_metal(index)?),
        #[cfg(feature = "rocm")]
        Backend::Rocm => Ok(Device::new_rocm(index)?),
        #[cfg(not(feature = "rocm"))]
        Backend::Rocm => anyhow::bail!("This worker was not built for ROCm"),
    }
}

#[cfg(all(test, feature = "cpu"))]
mod tests {
    use super::*;

    #[test]
    fn only_a_device_that_is_there_opens() {
        assert!(open(Backend::Cpu, 0).unwrap().is_cpu());
        assert!(open(Backend::Cpu, 1).is_err());
        assert!(open(Backend::Cuda, 0).is_err());
        assert!(open(Backend::Metal, 0).is_err());
        assert!(open(Backend::Rocm, 0).is_err());
    }
}

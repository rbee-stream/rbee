//! The devices of this machine that a worker can run on

use rbee_contract::{Backend, Device, DeviceType, ErrorCode, JobError};
use rbee_hive_device_detection::{detect_gpus, get_cpu_cores, get_system_ram_gb, GpuInfo};

/// Detect the devices: GPUs first, the CPU last.
pub(crate) fn detect() -> Vec<Device> {
    describe(&detect_gpus(), get_cpu_cores(), get_system_ram_gb())
}

fn describe(gpus: &GpuInfo, cpu_cores: u32, ram_gb: u32) -> Vec<Device> {
    let gpus = gpus.devices.iter().map(|gpu| Device {
        id: format!("GPU-{}", gpu.index),
        name: gpu.name.clone(),
        device_type: DeviceType::Gpu,
        backend: Backend::Cuda, // only NVIDIA GPUs are detected
        index: gpu.index,
        uuid: None,
        vram_gb: Some(gpu.vram_total_gb() as u32),
        compute_capability: Some(format!("{}.{}", gpu.compute_capability.0, gpu.compute_capability.1)),
    });
    let cpu = Device {
        id: "CPU-0".to_string(),
        name: format!("CPU ({} cores)", cpu_cores),
        device_type: DeviceType::Cpu,
        backend: Backend::Cpu,
        index: 0,
        uuid: None,
        vram_gb: Some(ram_gb),
        compute_capability: None,
    };
    gpus.chain([cpu]).collect()
}

/// The backend and device for a worker: what the request asks for, else the best of what `detect` finds.
pub(crate) async fn choose(
    backend: Option<Backend>,
    index: Option<u32>,
    detect: fn() -> Vec<Device>,
) -> anyhow::Result<(Backend, u32)> {
    if let Some(backend) = backend {
        return Ok((backend, index.unwrap_or(0)));
    }
    // A hanging GPU driver must hold neither the runtime nor a cancel.
    let devices = tokio::task::spawn_blocking(detect).await?;
    devices
        .iter()
        .find(|device| index.is_none_or(|index| device.index == index))
        .map(|device| (device.backend, device.index))
        .ok_or_else(|| {
            let message = format!("This machine has no device {}", index.unwrap_or(0));
            JobError::new(ErrorCode::InvalidRequest, message).into()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbee_contract::Capabilities;
    use rbee_hive_device_detection::GpuDevice;

    fn machine_with_gpu() -> Vec<Device> {
        let gpu = GpuDevice {
            index: 0,
            name: "NVIDIA GeForce RTX 3090".to_string(),
            vram_total_bytes: 24 << 30,
            vram_free_bytes: 24 << 30,
            compute_capability: (8, 6),
            pci_bus_id: String::new(),
        };
        describe(&GpuInfo::from_devices(vec![gpu]), 16, 62)
    }

    #[test]
    fn capabilities_are_what_the_client_expects() {
        let fixture = include_str!("../../../frontend/packages/client/fixtures/v0.2/capabilities.json");
        assert_eq!(Capabilities { devices: machine_with_gpu() }, serde_json::from_str(fixture).unwrap());
    }

    #[tokio::test]
    async fn a_worker_runs_on_what_was_asked_or_on_the_best_device() {
        let cpu = || describe(&GpuInfo::none(), 16, 62);
        assert_eq!(choose(None, None, machine_with_gpu).await.unwrap(), (Backend::Cuda, 0));
        assert_eq!(choose(None, None, cpu).await.unwrap(), (Backend::Cpu, 0));
        assert!(choose(None, Some(1), machine_with_gpu).await.is_err());

        let unasked = || panic!("a named backend needs no detection");
        assert_eq!(choose(Some(Backend::Cpu), None, unasked).await.unwrap(), (Backend::Cpu, 0));
        assert_eq!(choose(Some(Backend::Cuda), Some(1), unasked).await.unwrap(), (Backend::Cuda, 1));
    }
}

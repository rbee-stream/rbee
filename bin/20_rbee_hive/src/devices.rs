//! The devices of this machine that a worker can run on

use rbee_contract::{Backend, Device, DeviceType, ErrorCode, JobError};
use std::path::PathBuf;
use std::process::Stdio;
use std::time::Duration;
use tokio::process::Command;
use tokio::sync::watch;
use tokio::time::timeout;

/// nvidia-smi hangs with a broken driver
const ANSWER_LIMIT: Duration = Duration::from_secs(10);

/// Finds the devices
pub(crate) struct Devices {
    /// Where nvidia-smi can be
    path: String,
    /// Set once a GPU was found: a driver can come up later than the hive
    found: watch::Sender<Option<Vec<Device>>>,
}

impl Devices {
    pub(crate) fn new(path: String) -> Self {
        Self { path, found: watch::Sender::new(None) }
    }

    /// The devices: GPUs first, the CPU last
    pub(crate) async fn all(&self) -> Vec<Device> {
        if let Some(devices) = self.found.borrow().clone() {
            return devices;
        }
        let cores = std::thread::available_parallelism().map_or(1, |cores| cores.get());
        let apple = cfg!(all(target_os = "macos", target_arch = "aarch64"));
        let devices = describe(&self.nvidia_smi().await, apple, cores, ram_gb());
        if devices.len() > 1 {
            self.found.send_if_modified(|found| {
                let first = found.is_none();
                found.get_or_insert_with(|| devices.clone());
                first
            });
        }
        devices
    }

    /// The devices, once a GPU was found
    pub(crate) fn found(&self) -> watch::Receiver<Option<Vec<Device>>> {
        self.found.subscribe()
    }

    /// One line for each card, nothing without cards
    async fn nvidia_smi(&self) -> String {
        let mut paths = std::env::split_paths(&self.path).map(|folder| folder.join("nvidia-smi"));
        let Some(program) = paths.find(|path: &PathBuf| path.is_file()) else { return String::new() };
        let mut command = Command::new(program);
        command.args(["--query-gpu=index,uuid,name,memory.total,compute_cap", "--format=csv,noheader,nounits"]);
        command.stdin(Stdio::null()).kill_on_drop(true);
        match timeout(ANSWER_LIMIT, command.output()).await {
            Ok(Ok(output)) if output.status.success() => String::from_utf8_lossy(&output.stdout).into_owned(),
            Ok(Ok(output)) => {
                tracing::warn!("nvidia-smi failed: {}", String::from_utf8_lossy(&output.stderr).trim());
                String::new()
            }
            Ok(Err(error)) => {
                tracing::warn!("Could not run nvidia-smi: {error}");
                String::new()
            }
            Err(_) => {
                tracing::warn!("nvidia-smi gave no answer in {} s", ANSWER_LIMIT.as_secs());
                String::new()
            }
        }
    }
}

fn ram_gb() -> u32 {
    let mut system = sysinfo::System::new();
    system.refresh_memory();
    (system.total_memory() >> 30) as u32
}

/// The devices of a machine with this answer of nvidia-smi. `apple` says whether it is an Apple Silicon Mac.
fn describe(nvidia_smi: &str, apple: bool, cores: usize, ram_gb: u32) -> Vec<Device> {
    let metal = apple.then(|| Device {
        id: "GPU-0".to_string(),
        name: "Apple Silicon GPU".to_string(),
        device_type: DeviceType::Gpu,
        backend: Backend::Metal,
        index: 0,
        uuid: None,
        vram_gb: None,
        compute_capability: None,
    });
    let cpu = Device {
        id: "CPU-0".to_string(),
        name: format!("CPU ({cores} cores)"),
        device_type: DeviceType::Cpu,
        backend: Backend::Cpu,
        index: 0,
        uuid: None,
        vram_gb: Some(ram_gb),
        compute_capability: None,
    };
    nvidia_smi.lines().filter_map(card).chain(metal).chain([cpu]).collect()
}

/// The card on a line of nvidia-smi. A number that it does not know is "[N/A]".
fn card(line: &str) -> Option<Device> {
    let fields: Vec<&str> = line.split(',').map(str::trim).collect();
    let [index, uuid, name, memory, compute] = fields[..] else { return None };
    let index = index.parse().ok()?;
    if !uuid.starts_with("GPU-") {
        return None;
    }
    Some(Device {
        id: format!("GPU-{index}"),
        name: name.to_string(),
        device_type: DeviceType::Gpu,
        backend: Backend::Cuda,
        index,
        uuid: Some(uuid.to_string()),
        vram_gb: memory.parse::<u32>().ok().map(|mib| mib / 1024),
        compute_capability: compute.parse::<f32>().is_ok().then(|| compute.to_string()),
    })
}

/// The device for a worker: the first that is what the request asks for
pub(crate) fn choose(devices: &[Device], backend: Option<Backend>, index: Option<u32>) -> Result<&Device, JobError> {
    let asked = |device: &&Device| {
        backend.is_none_or(|backend| device.backend == backend) && index.is_none_or(|index| device.index == index)
    };
    devices.iter().find(asked).ok_or_else(|| {
        let backend = backend.map(|backend| format!("{backend} ")).unwrap_or_default();
        let message = format!("This machine has no {backend}device {}", index.unwrap_or(0));
        JobError::new(ErrorCode::InvalidRequest, message)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rbee_contract::Capabilities;

    const RTX_3090: &str = "0, GPU-5a1f3c52-8a0e-4a37-9d6b-0c4f7f1e2a90, NVIDIA GeForce RTX 3090, 24576, 8.6\n";

    #[test]
    fn capabilities_are_what_the_client_expects() {
        let fixture = include_str!("../../../frontend/packages/client/fixtures/capabilities.json");
        let devices = describe(RTX_3090, false, 16, 62);
        assert_eq!(Capabilities { devices }, serde_json::from_str(fixture).unwrap());
    }

    #[test]
    fn a_line_that_is_not_a_card_hides_no_other_card() {
        let lines = format!("Unable to determine the device handle\n{RTX_3090}1, GPU-b, T4, [N/A], [N/A]\n2, GPU-c\n3, [N/A], T4, 1, 1\n");
        let devices = describe(&lines, false, 16, 62);
        let ids: Vec<&str> = devices.iter().map(|device| device.id.as_str()).collect();
        assert_eq!(ids, ["GPU-0", "GPU-1", "CPU-0"]);
        assert_eq!((devices[1].vram_gb, devices[1].compute_capability.as_deref()), (None, None));
    }

    #[test]
    fn a_worker_runs_on_what_was_asked_or_on_the_best_device() {
        let chosen = |devices: &[Device], backend, index| {
            choose(devices, backend, index).map(|device| (device.backend, device.index)).map_err(|error| error.code)
        };
        let (cuda, metal) = (describe(RTX_3090, false, 16, 62), describe("", true, 8, 16));
        assert_eq!(chosen(&cuda, None, None), Ok((Backend::Cuda, 0)));
        assert_eq!(chosen(&cuda, Some(Backend::Cpu), None), Ok((Backend::Cpu, 0)));
        assert_eq!(chosen(&metal, None, None), Ok((Backend::Metal, 0)));
        assert_eq!(chosen(&describe("", false, 16, 62), None, None), Ok((Backend::Cpu, 0)));
        for (backend, index) in [(None, Some(1)), (Some(Backend::Cuda), Some(1)), (Some(Backend::Metal), None)] {
            assert_eq!(chosen(&cuda, backend, index), Err(ErrorCode::InvalidRequest), "{backend:?} {index:?}");
        }
    }

    #[tokio::test]
    async fn a_card_is_remembered_and_its_absence_is_not() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("nvidia-smi");
        let devices = Devices::new(folder.path().display().to_string());
        assert_eq!(devices.all().await.len(), 1);

        std::fs::write(&program, format!("#!/bin/sh\nprintf '{RTX_3090}'\n")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(devices.all().await[0].id, "GPU-0");
        std::fs::remove_file(&program).unwrap();
        assert_eq!(devices.all().await[0].id, "GPU-0");
    }
}

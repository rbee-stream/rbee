//! The devices of this machine that a worker can run on

use rbee_contract::{Backend, Device, DeviceType};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::process::Command;
use tokio::sync::{watch, Mutex};
use tokio::time::{timeout, Instant};

/// nvidia-smi hangs with a broken driver. Less than any caller of the hive waits for an answer.
const ANSWER_LIMIT: Duration = Duration::from_secs(5);
/// How long nvidia-smi is not asked again after it failed
const FAILURE_COUNTS: Duration = Duration::from_secs(60);

/// Finds the devices
#[derive(Clone)]
pub(crate) struct Devices {
    /// Where nvidia-smi can be
    path: String,
    /// Set once a GPU was found: a driver can come up later than the hive
    found: watch::Sender<Option<Vec<Device>>>,
    /// When nvidia-smi failed. Locked while it is asked, so that one answer is for all who wait
    failed: Arc<Mutex<Option<Instant>>>,
}

impl Devices {
    pub(crate) fn new(path: String) -> Self {
        Self { path, found: watch::Sender::new(None), failed: Arc::default() }
    }

    /// The devices: GPUs first, the CPU last
    pub(crate) async fn all(&self) -> Vec<Device> {
        if let Some(devices) = self.found.borrow().clone() {
            return devices;
        }
        let this = self.clone();
        // A task of its own, so that a caller that goes does not end the look of the others.
        tokio::spawn(async move { this.look().await }).await.expect("a look does not panic")
    }

    async fn look(&self) -> Vec<Device> {
        let mut failed = self.failed.lock().await;
        if let Some(devices) = self.found.borrow().clone() {
            return devices;
        }
        let answer = if failed.is_some_and(|at| at.elapsed() < FAILURE_COUNTS) {
            String::new()
        } else {
            let answer = self.nvidia_smi().await;
            *failed = answer.is_none().then(Instant::now);
            answer.unwrap_or_default()
        };
        let cores = std::thread::available_parallelism().map_or(1, |cores| cores.get());
        let apple = cfg!(all(target_os = "macos", target_arch = "aarch64"));
        let devices = describe(&answer, apple, cores, ram_gb());
        if devices.len() > 1 {
            self.found.send_replace(Some(devices.clone()));
        }
        devices
    }

    /// The devices, once a GPU was found
    pub(crate) fn found(&self) -> watch::Receiver<Option<Vec<Device>>> {
        self.found.subscribe()
    }

    /// One line for each card, nothing without the program, `None` when it failed
    async fn nvidia_smi(&self) -> Option<String> {
        let mut paths = std::env::split_paths(&self.path).map(|folder| folder.join("nvidia-smi"));
        let Some(program) = paths.find(|path: &PathBuf| path.is_file()) else { return Some(String::new()) };
        let mut command = Command::new(program);
        command.args(["--query-gpu=index,uuid,name,memory.total,compute_cap", "--format=csv,noheader,nounits"]);
        command.stdin(Stdio::null()).kill_on_drop(true);
        match timeout(ANSWER_LIMIT, command.output()).await {
            Ok(Ok(output)) if output.status.success() => Some(String::from_utf8_lossy(&output.stdout).into_owned()),
            Ok(Ok(output)) => {
                tracing::warn!("nvidia-smi failed: {}", String::from_utf8_lossy(&output.stderr).trim());
                None
            }
            Ok(Err(error)) => {
                tracing::warn!("Could not run nvidia-smi: {error}");
                None
            }
            Err(_) => {
                tracing::warn!("nvidia-smi gave no answer in {} s", ANSWER_LIMIT.as_secs());
                None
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
pub(crate) fn describe(nvidia_smi: &str, apple: bool, cores: usize, ram_gb: u32) -> Vec<Device> {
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

    #[tokio::test(start_paused = true)]
    async fn a_program_that_hangs_is_waited_for_once() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("nvidia-smi");
        std::fs::write(&program, "#!/bin/sh\nexec sleep 60\n").unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        let devices = Devices::new(folder.path().display().to_string());
        let since = Instant::now();
        let seconds = || since.elapsed().as_secs();

        // One caller goes before the answer.
        assert!(timeout(Duration::from_secs(2), devices.all()).await.is_err());
        let (first, second) = tokio::join!(devices.all(), devices.all());
        assert_eq!((first.len(), second.len(), seconds()), (1, 1, 5));
        assert_eq!((devices.all().await.len(), seconds()), (1, 5));

        // A driver that came up is found a minute later.
        std::fs::remove_file(&program).unwrap();
        std::fs::write(&program, format!("#!/bin/sh\nprintf '{RTX_3090}'\n")).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(devices.all().await.len(), 1);
        tokio::time::advance(FAILURE_COUNTS).await;
        tokio::time::resume();
        assert_eq!(devices.all().await[0].id, "GPU-0");
    }
}

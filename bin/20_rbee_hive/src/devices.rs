//! The devices of this machine that a worker can run on

use rbee_contract::{Backend, Device, DeviceType};
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::Duration;
use tokio::process::Command;
use tokio::sync::{watch, Mutex};
use tokio::time::{timeout, Instant};

/// How long a request waits for nvidia-smi. Less than any caller of the hive waits for an answer.
const ANSWER_LIMIT: Duration = Duration::from_secs(5);
/// How long nvidia-smi may run. Without persistence mode the driver sets up each card again for it, which can take
/// longer than a request waits, and with a broken driver it hangs.
const RUN_LIMIT: Duration = Duration::from_secs(60);
/// How long nvidia-smi is not asked again after it told of a card or failed
const ANSWER_COUNTS: Duration = Duration::from_secs(60);

/// What is known of the devices
#[derive(Clone, Default)]
pub(crate) struct Look {
    /// GPUs first, the CPU last. After a failure also the cards that were found before
    pub(crate) devices: Vec<Device>,
    /// Why nvidia-smi did not tell the cards
    pub(crate) failure: Option<String>,
}

impl Look {
    /// Without the cards that nvidia-smi knows
    pub(crate) fn without_cards() -> Self {
        Self { devices: devices(""), failure: None }
    }

    pub(crate) fn has(&self, backend: Backend, index: u32) -> bool {
        self.devices.iter().any(|device| (device.backend, device.index) == (backend, index))
    }
}

/// Finds the devices
#[derive(Clone)]
pub(crate) struct Devices {
    /// Where nvidia-smi can be
    path: String,
    last: watch::Sender<Look>,
    /// nvidia-smi runs for longer than a request waits. `last` tells that as a failure until it answers
    late: watch::Sender<bool>,
    /// As [`ANSWER_LIMIT`]
    pub(crate) answer_limit: Duration,
    /// When the last look was. Locked while nvidia-smi is asked, so that one answer is for all who wait
    looked: Arc<Mutex<Option<Instant>>>,
}

impl Devices {
    pub(crate) fn new(path: String) -> Self {
        Self {
            path,
            last: watch::Sender::default(),
            late: watch::Sender::default(),
            answer_limit: ANSWER_LIMIT,
            looked: Arc::default(),
        }
    }

    /// The devices for a request, which does not wait for a late nvidia-smi
    pub(crate) async fn all(&self) -> Look {
        let mut late = self.late.subscribe();
        tokio::select! {
            biased;
            _ = late.wait_for(|late| *late) => self.last.borrow().clone(),
            look = self.look(ANSWER_COUNTS) => look,
        }
    }

    /// The devices, however long nvidia-smi takes, not older than `age` when there are cards or nvidia-smi failed.
    /// Without either they are always looked for again: a driver can come up later than the hive.
    pub(crate) async fn look(&self, age: Duration) -> Look {
        let this = self.clone();
        // A task of its own, so that a caller that goes does not end the look of the others.
        tokio::spawn(async move { this.look_now(age).await }).await.expect("a look does not panic")
    }

    async fn look_now(&self, age: Duration) -> Look {
        let mut looked = self.looked.lock().await;
        let last = self.last.borrow().clone();
        if looked.is_some_and(|at| at.elapsed() < age) && (last.failure.is_some() || last.devices.len() > 1) {
            return last;
        }
        let mut asked = std::pin::pin!(self.nvidia_smi());
        let answer = match timeout(self.answer_limit, &mut asked).await {
            Ok(answer) => answer,
            Err(_) => {
                self.tell(Err(format!("nvidia-smi gave no answer in {} s", self.answer_limit.as_secs())));
                self.late.send_replace(true);
                asked.await
            }
        };
        let look = self.tell(answer);
        *looked = Some(Instant::now());
        self.late.send_replace(false);
        look
    }

    fn tell(&self, nvidia_smi: Result<String, String>) -> Look {
        let look = match nvidia_smi {
            Ok(answer) => Look { devices: devices(&answer), failure: None },
            Err(failure) => {
                tracing::warn!("{failure}");
                let known = self.last.borrow().devices.clone();
                Look { devices: if known.is_empty() { devices("") } else { known }, failure: Some(failure) }
            }
        };
        self.last.send_replace(look.clone());
        look
    }

    /// The last look. It has no devices before the first one.
    pub(crate) fn last(&self) -> watch::Receiver<Look> {
        self.last.subscribe()
    }

    /// One line for each card, nothing without the program, or how it failed
    async fn nvidia_smi(&self) -> Result<String, String> {
        let mut paths = std::env::split_paths(&self.path).map(|folder| folder.join("nvidia-smi"));
        let Some(program) = paths.find(|path: &PathBuf| path.is_file()) else { return Ok(String::new()) };
        let mut command = Command::new(program);
        command.args(["--query-gpu=index,uuid,name,memory.total,compute_cap", "--format=csv,noheader,nounits"]);
        command.stdin(Stdio::null()).kill_on_drop(true);
        let output = match timeout(RUN_LIMIT, command.output()).await {
            Ok(Ok(output)) => output,
            Ok(Err(error)) => return Err(format!("Could not run nvidia-smi: {error}")),
            Err(_) => return Err(format!("nvidia-smi gave no answer in {} s", RUN_LIMIT.as_secs())),
        };
        let told = String::from_utf8_lossy(&output.stdout).into_owned();
        if output.status.success() {
            return Ok(told);
        }
        // It tells most of its errors on stdout.
        let error = String::from_utf8_lossy(&output.stderr);
        let reason = [error.trim(), told.trim()].into_iter().find(|text| !text.is_empty()).map(str::to_string);
        Err(format!("nvidia-smi failed: {}", reason.unwrap_or_else(|| output.status.to_string())))
    }
}

/// The devices of this machine with this answer of nvidia-smi
fn devices(nvidia_smi: &str) -> Vec<Device> {
    let cores = std::thread::available_parallelism().map_or(1, |cores| cores.get());
    let apple = cfg!(all(target_os = "macos", target_arch = "aarch64"));
    describe(nvidia_smi, apple, cores, ram_gb())
}

fn ram_gb() -> u32 {
    // It is an error only on a system that the crate does not know.
    sysinfo::System::new().map_or(0, |mut system| {
        system.refresh_memory();
        (system.total_memory() >> 30) as u32
    })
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
        obstacle: None,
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
        obstacle: None,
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
        // Many cards tell some MiB less than they are sold with.
        vram_gb: memory.parse::<u32>().ok().map(|mib| mib.saturating_add(512) / 1024),
        compute_capability: compute.parse::<f32>().is_ok().then(|| compute.to_string()),
        obstacle: None,
    })
}

#[cfg(test)]
pub(crate) mod tests {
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
    fn the_memory_of_a_card_is_the_nearest_number_of_gb() {
        for (mib, gb) in [(24564, 24), (12282, 12), (24576, 24), (6144, 6), (11264, 11), (16376, 16)] {
            let devices = describe(&format!("0, GPU-a, RTX, {mib}, 8.9\n"), false, 16, 62);
            assert_eq!(devices[0].vram_gb, Some(gb), "{mib}");
        }
    }

    /// Put this script there, also in the place of one that runs. A shell writes it: a program that this process has open
    /// can not run, and what another test starts at that moment has it open too.
    pub(crate) fn put(program: &std::path::Path, script: &str) {
        let write = r#"printf '#!/bin/sh\n%s\n' "$2" > "$1.new" && chmod 755 "$1.new" && mv "$1.new" "$1""#;
        let written = std::process::Command::new("sh").args(["-c", write, "sh"]).arg(program).arg(script).status();
        assert!(written.unwrap().success());
    }

    /// The first look can come while only one card has a driver, and a later one while the driver starts again.
    #[tokio::test]
    async fn a_second_card_is_found_later_and_a_failure_hides_none() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("nvidia-smi");
        let devices = Devices::new(folder.path().display().to_string());
        put(&program, &format!("printf '{RTX_3090}'"));
        assert_eq!(devices.all().await.devices.len(), 2);
        put(&program, &format!("printf '{RTX_3090}1, GPU-b, T4, 16384, 7.5\\n'"));
        assert_eq!(devices.all().await.devices.len(), 2);
        assert_eq!(devices.look(Duration::ZERO).await.devices.len(), 3);
        put(&program, "echo 'NVIDIA-SMI has failed'; exit 9");
        let look = devices.look(Duration::ZERO).await;
        assert_eq!((look.devices.len(), look.failure.as_deref()), (3, Some("nvidia-smi failed: NVIDIA-SMI has failed")));
    }

    #[tokio::test]
    async fn a_card_is_remembered_and_its_absence_is_not() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("nvidia-smi");
        let devices = Devices::new(folder.path().display().to_string());
        assert_eq!(devices.all().await.devices.len(), 1);

        put(&program, &format!("printf '{RTX_3090}'"));
        assert_eq!(devices.all().await.devices[0].id, "GPU-0");
        std::fs::remove_file(&program).unwrap();
        assert_eq!(devices.all().await.devices[0].id, "GPU-0");
    }

    #[tokio::test(start_paused = true)]
    async fn a_program_that_hangs_is_waited_for_once() {
        let folder = tempfile::tempdir().unwrap();
        let program = folder.path().join("nvidia-smi");
        put(&program, "exec sleep 60");
        let devices = Devices::new(folder.path().display().to_string());
        let since = Instant::now();
        let seconds = || since.elapsed().as_secs();

        // One caller goes before the answer.
        assert!(timeout(Duration::from_secs(2), devices.all()).await.is_err());
        let (first, second) = tokio::join!(devices.all(), devices.all());
        assert_eq!((first.devices.len(), second.devices.len(), seconds()), (1, 1, 5));
        assert_eq!((devices.all().await.devices.len(), seconds()), (1, 5));
        assert_eq!(first.failure.as_deref(), Some("nvidia-smi gave no answer in 5 s"));

        // A driver that came up is found a minute after the program was given up.
        put(&program, &format!("printf '{RTX_3090}'"));
        assert_eq!(devices.all().await.devices.len(), 1);
        let mut late = devices.late.subscribe();
        timeout(Duration::from_secs(90), late.wait_for(|late| !late)).await.unwrap().unwrap();
        assert_eq!(seconds(), 60);
        assert_eq!((devices.all().await.devices.len(), seconds()), (1, 60));
        tokio::time::advance(ANSWER_COUNTS).await;
        tokio::time::resume();
        assert_eq!(devices.all().await.devices[0].id, "GPU-0");
    }

    #[tokio::test]
    async fn a_late_answer_counts_although_no_request_waited_for_it() {
        let folder = tempfile::tempdir().unwrap();
        let go = folder.path().join("go");
        let script = format!("until [ -e '{}' ]; do sleep 0.05; done; printf '{RTX_3090}'", go.display());
        put(&folder.path().join("nvidia-smi"), &script);
        let mut devices = Devices::new(folder.path().display().to_string());
        devices.answer_limit = Duration::from_millis(100);
        let look = devices.all().await;
        assert!(look.devices.len() == 1 && look.failure.is_some());

        let mut last = devices.last();
        std::fs::write(&go, "").unwrap();
        let found = timeout(Duration::from_secs(20), last.wait_for(|look| look.failure.is_none())).await;
        assert_eq!(found.unwrap().unwrap().devices[0].id, "GPU-0");
    }
}

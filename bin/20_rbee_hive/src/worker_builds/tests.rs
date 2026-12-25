//! Downloads from a file server on this machine

use super::*;
use crate::devices::describe as devices_of;
use crate::job_router::HiveState;
use axum::body::{Body, Bytes};
use axum::extract::{Path as UrlPath, State};
use axum::response::{IntoResponse, Response as Answer};
use rbee_contract::{JobEvent, PROTOCOL};
use rbee_jobs::{Cancel, Jobs, Policy};
use std::convert::Infallible;
use tokio::sync::{oneshot, watch};

const LINUX: Platform = Platform { os: "linux", arch: "x86_64", avx2: true };
const CPU_ARCHIVE: &str = "llm-worker-rbee-linux-x86_64-cpu.tar.gz";
const CPU_PROGRAM: &str = "llm-worker-rbee-cpu";

#[derive(Clone)]
enum Served {
    Whole(Vec<u8>),
    /// The connection ends in the middle
    Cut(Vec<u8>),
    /// The file never ends
    Endless,
    /// Nothing comes after the start
    Stalled,
}

/// The files of a release
#[derive(Clone)]
struct Release {
    files: Arc<Mutex<HashMap<&'static str, Served>>>,
    asked: Arc<Mutex<Vec<String>>>,
    /// How many endless files are being sent
    sending: watch::Sender<usize>,
}

struct Sending(watch::Sender<usize>);

impl Drop for Sending {
    fn drop(&mut self) {
        self.0.send_modify(|count| *count -= 1);
    }
}

async fn serve(State(release): State<Release>, UrlPath(name): UrlPath<String>) -> Answer {
    let file = release.files.lock().unwrap().get(name.as_str()).cloned();
    release.asked.lock().unwrap().push(name);
    match file {
        None => StatusCode::NOT_FOUND.into_response(),
        Some(Served::Whole(bytes)) => bytes.into_response(),
        Some(Served::Cut(bytes)) => {
            let half = Bytes::copy_from_slice(&bytes[..bytes.len() / 2]);
            let parts = futures::stream::iter([Ok(half), Err(io::Error::other("cut"))]);
            ([("content-length", bytes.len().to_string())], Body::from_stream(parts)).into_response()
        }
        Some(Served::Stalled) => Body::from_stream(futures::stream::pending::<Result<Bytes, Infallible>>()).into_response(),
        Some(Served::Endless) => {
            release.sending.send_modify(|count| *count += 1);
            let sending = Sending(release.sending);
            let parts = futures::stream::unfold(sending, |sending| async {
                tokio::time::sleep(Duration::from_millis(1)).await;
                Some((Ok::<_, Infallible>(Bytes::from(vec![0; 1024])), sending))
            });
            Body::from_stream(parts).into_response()
        }
    }
}

struct Test {
    folder: tempfile::TempDir,
    release: Release,
    builds: Arc<WorkerBuilds>,
    jobs: Jobs,
}

impl Test {
    /// A release with these files
    async fn new(files: impl IntoIterator<Item = (&'static str, Served)>) -> Self {
        let folder = tempfile::tempdir().unwrap();
        let release = Release {
            files: Arc::new(Mutex::new(files.into_iter().collect())),
            asked: Arc::default(),
            sending: watch::Sender::new(0),
        };
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut builds = HiveState::builds_in_folder(folder.path());
        builds.release_url = format!("http://{}/files", listener.local_addr().unwrap());
        let routes = axum::Router::new().route("/files/{name}", axum::routing::get(serve)).with_state(release.clone());
        tokio::spawn(async move { axum::serve(listener, routes).await.unwrap() });
        // What a hive of an older version left behind
        let old = builds.folder.join("0.0.1");
        std::fs::create_dir_all(&old).unwrap();
        std::fs::write(old.join(CPU_PROGRAM), "old").unwrap();
        Self { folder, release, builds: Arc::new(builds), jobs: Jobs::default() }
    }

    /// A release with the CPU worker in this archive
    async fn with_archive(archive: Vec<u8>) -> Self {
        let sums = sums_of(&archive);
        Self::new([(SUMS, sums), (CPU_ARCHIVE, Served::Whole(archive))]).await
    }

    /// The id of a job that looks for a program, and what it finds
    fn start(&self, backend: Backend) -> (String, oneshot::Receiver<Result<PathBuf>>) {
        let (sender, found) = oneshot::channel();
        let builds = self.builds.clone();
        let work = move |job: JobCtx| async move {
            let result = builds.ensure(WorkerKind::Llm, backend, &job).await;
            let failed = result.is_err();
            let _ = sender.send(result);
            ensure!(!failed, "failed");
            Ok(())
        };
        (self.jobs.start(Policy::ToEnd, work).unwrap(), found)
    }

    async fn ensure(&self, backend: Backend) -> Result<PathBuf> {
        self.start(backend).1.await.unwrap()
    }

    fn asked(&self) -> Vec<String> {
        std::mem::take(&mut *self.release.asked.lock().unwrap())
    }

    /// All files in the folder of the programs
    fn files(&self) -> Vec<String> {
        let mut found = Vec::new();
        for version in std::fs::read_dir(&self.builds.folder).unwrap().map(|entry| entry.unwrap().path()) {
            for file in std::fs::read_dir(version).unwrap().map(|entry| entry.unwrap().path()) {
                found.push(file.strip_prefix(&self.builds.folder).unwrap().display().to_string());
            }
        }
        found.sort();
        found
    }

    fn add_beside(&self, version: &str) -> PathBuf {
        self.add_script_beside(Backend::Cpu, &format!("echo 'llm-worker-rbee {version}'"))
    }

    fn add_script_beside(&self, backend: Backend, script: &str) -> PathBuf {
        std::fs::create_dir_all(&self.builds.beside).unwrap();
        let path = self.builds.beside.join(WorkerKind::Llm.program(backend));
        crate::devices::tests::put(&path, script);
        path
    }
}

const ONLY_OLD: [&str; 1] = ["0.0.1/llm-worker-rbee-cpu"];

fn sums_of(archive: &[u8]) -> Served {
    let sum = format!("{:x}", Sha256::digest(archive));
    Served::Whole(format!("{}  other.tar.gz\n{sum}  {CPU_ARCHIVE}\n", "0".repeat(64)).into_bytes())
}

/// An archive with files of this name and kind. Their text is "program".
fn archive(files: &[(&str, tar::EntryType)]) -> Vec<u8> {
    let mut archive = tar::Builder::new(flate2::write::GzEncoder::new(Vec::new(), Default::default()));
    for (name, kind) in files {
        let text: &[u8] = if kind.is_file() { b"program" } else { b"" };
        let mut header = tar::Header::new_gnu();
        // `set_path` would refuse some names.
        header.as_old_mut().name[..name.len()].copy_from_slice(name.as_bytes());
        header.set_entry_type(*kind);
        header.set_mode(0o600);
        header.set_size(text.len() as u64);
        if !kind.is_file() && !kind.is_dir() {
            header.set_link_name("/bin/sh").unwrap();
        }
        header.set_cksum();
        archive.append(&header, text).unwrap();
    }
    archive.into_inner().unwrap().finish().unwrap()
}

/// As release.yml packs it
fn good_archive() -> Vec<u8> {
    archive(&[("./", tar::EntryType::Directory), ("./llm-worker-rbee-cpu", tar::EntryType::Regular)])
}

#[tokio::test]
async fn a_program_is_downloaded_once_and_replaces_older_versions() {
    let test = Test::with_archive(good_archive()).await;
    let path = test.ensure(Backend::Cpu).await.unwrap();
    assert_eq!(test.asked(), [SUMS, CPU_ARCHIVE]);
    assert_eq!(path, test.folder.path().join("workers").join(VERSION).join(CPU_PROGRAM));
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "program");
    assert_eq!(path.metadata().unwrap().permissions().mode() & 0o777, 0o755);
    assert_eq!(test.files(), [format!("{VERSION}/{CPU_PROGRAM}")]);
    let installed = InstalledWorker {
        kind: WorkerKind::Llm,
        backend: Backend::Cpu,
        version: VERSION.into(),
        size: 7,
        path: path.display().to_string(),
    };
    assert_eq!(test.builds.installed(), [installed]);

    assert_eq!(test.ensure(Backend::Cpu).await.unwrap(), path);
    assert_eq!(test.asked(), [""; 0]);
}

#[tokio::test]
async fn two_at_once_download_once() {
    let test = Test::with_archive(good_archive()).await;
    let (first, second) = tokio::join!(test.ensure(Backend::Cpu), test.ensure(Backend::Cpu));
    assert_eq!(first.unwrap(), second.unwrap());
    assert_eq!(test.asked(), [SUMS, CPU_ARCHIVE]);
}

#[tokio::test]
async fn a_file_that_is_not_the_released_one_is_refused() {
    use tar::EntryType::{Regular, Symlink};
    let good = || Served::Whole(good_archive());
    let listed = |archive: Vec<u8>| vec![(SUMS, sums_of(&archive)), (CPU_ARCHIVE, Served::Whole(archive))];
    let outside = archive(&[(CPU_PROGRAM, Regular), ("../evil", Regular)]);
    let cases = [
        (vec![(SUMS, sums_of(b"another")), (CPU_ARCHIVE, good())], "its SHA-256 is"),
        (vec![(CPU_ARCHIVE, good())], "SHA256SUMS. A development version has no release: build llm-worker-rbee-cpu into"),
        (vec![(SUMS, Served::Whole(b"abc  other.tar.gz\n".to_vec())), (CPU_ARCHIVE, good())], "does not list"),
        (vec![(SUMS, sums_of(&good_archive()))], "cpu.tar.gz. A development version has no release"),
        (vec![(SUMS, sums_of(&good_archive())), (CPU_ARCHIVE, Served::Cut(good_archive()))], "error"),
        (listed(outside), "'../evil'"),
        (listed(archive(&[("/llm-worker-rbee-cpu", Regular)])), "'/llm-worker-rbee-cpu'"),
        (listed(archive(&[(CPU_PROGRAM, Symlink)])), "it has no llm-worker-rbee-cpu"),
        (listed(archive(&[("bin/llm-worker-rbee-cpu", Regular)])), "it has no llm-worker-rbee-cpu"),
        (listed(b"not an archive".to_vec()), "Refused"),
    ];
    for (files, reason) in cases {
        let test = Test::new(files).await;
        let error = format!("{:#}", test.ensure(Backend::Cpu).await.unwrap_err());
        assert!(error.starts_with("Could not install the cpu worker: ") && error.contains(reason), "{reason}: {error}");
        assert_eq!(test.files(), ONLY_OLD, "{reason}");
        assert!(!test.folder.path().join("workers/evil").exists());
    }
}

#[tokio::test]
async fn a_cancel_stops_the_download_and_leaves_nothing() {
    let test = Test::new([(SUMS, sums_of(b"")), (CPU_ARCHIVE, Served::Endless)]).await;
    let (id, found) = test.start(Backend::Cpu);
    let mut sending = test.release.sending.subscribe();
    let limit = Duration::from_secs(10);
    timeout(limit, sending.wait_for(|count| *count == 1)).await.unwrap().unwrap();
    // The lock is taken, so a second one waits, and can be cancelled too.
    let (waiting, _) = test.start(Backend::Cpu);
    let error = test.builds.remove(WorkerKind::Llm, Backend::Cpu, |_| None).unwrap_err();
    assert_eq!(error.downcast::<JobError>().unwrap().code, ErrorCode::Conflict);
    assert_eq!(test.jobs.cancel(&waiting).await, Some(Cancel::Ended(JobEvent::Cancelled)));

    assert_eq!(test.jobs.cancel(&id).await, Some(Cancel::Ended(JobEvent::Cancelled)));
    assert!(found.await.unwrap().is_err());
    timeout(limit, sending.wait_for(|count| *count == 0)).await.expect("it still sends").unwrap();
    assert_eq!(test.files(), ONLY_OLD);
}

#[tokio::test]
async fn a_server_that_sends_nothing_is_given_up() {
    let test = Test::new([(SUMS, Served::Stalled)]).await;
    let (_, found) = test.start(Backend::Cpu);
    while test.release.asked.lock().unwrap().is_empty() {
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    tokio::time::sleep(Duration::from_millis(50)).await;
    tokio::time::pause();
    let since = tokio::time::Instant::now();
    let error = found.await.unwrap().unwrap_err();
    assert!(format!("{error:#}").ends_with("The server sent nothing for 60 s"), "{error:#}");
    assert_eq!(error.downcast::<JobError>().unwrap().code, ErrorCode::Unavailable);
    assert!(since.elapsed() <= Duration::from_secs(60), "{:?}", since.elapsed());
}

#[tokio::test]
async fn a_backend_without_a_released_worker_is_refused_without_a_question() {
    let test = Test::with_archive(good_archive()).await;
    for backend in [Backend::Rocm, Backend::Metal] {
        let error = test.ensure(backend).await.unwrap_err().downcast::<JobError>().unwrap();
        let message = format!("no {backend} worker is released for linux x86_64");
        assert_eq!(error, JobError::new(ErrorCode::InvalidRequest, message));
    }
    assert_eq!(test.asked(), [""; 0]);
}

#[tokio::test]
async fn a_processor_without_avx2_gets_no_released_cpu_worker_and_uses_none() {
    let mut test = Test::with_archive(good_archive()).await;
    let installed = test.ensure(Backend::Cpu).await.unwrap();
    test.asked();
    // The home folder can come from another machine.
    let builds = Arc::get_mut(&mut test.builds).unwrap();
    builds.platform.avx2 = false;
    let error = test.ensure(Backend::Cpu).await.unwrap_err().downcast::<JobError>().unwrap();
    assert!(error.code == ErrorCode::InvalidRequest && error.message.contains("AVX2"), "{error:?}");
    assert!(installed.is_file());
    assert_eq!(test.asked(), [""; 0]);
    let beside = test.add_beside(&worker_version(VERSION));
    assert_eq!(test.ensure(Backend::Cpu).await.unwrap(), beside);
}

#[tokio::test]
async fn only_a_program_of_the_same_version_beside_the_hive_is_used() {
    let test = Test::with_archive(good_archive()).await;
    let beside = test.add_beside(&worker_version(VERSION));
    assert_eq!(test.ensure(Backend::Cpu).await.unwrap(), beside);
    assert_eq!((test.asked(), test.files()), (vec![], ONLY_OLD.map(String::from).to_vec()));
    // It is not a downloaded one.
    assert_eq!(test.builds.installed(), []);

    for other in [
        format!("9.9.9 (protocol {PROTOCOL})"),
        format!("1{}", worker_version(VERSION)),
        format!("{VERSION} (protocol {})", PROTOCOL + 1),
        VERSION.to_string(),
    ] {
        test.add_beside(&other);
        assert_ne!(test.ensure(Backend::Cpu).await.unwrap(), beside, "{other}");
    }
    assert_eq!(test.asked(), [SUMS, CPU_ARCHIVE]);
}

#[tokio::test]
async fn a_program_beside_the_hive_that_is_not_used_is_named_with_the_reason() {
    const LIBRARY: &str = "error while loading shared libraries: libcublas.so.13: cannot open shared object file";
    // A release without files
    let test = Test::new([]).await;
    let missing = format!("echo '{LIBRARY}' >&2; exit 127");
    for (backend, script, said, code) in [
        (Backend::Cuda, missing.as_str(), LIBRARY, ErrorCode::NotFound),
        (Backend::Cuda, "echo 'llm-worker-rbee 9.9.9 (protocol 1)'", "llm-worker-rbee 9.9.9", ErrorCode::NotFound),
        (Backend::Cuda, "exit 3", "exit status: 3", ErrorCode::NotFound),
        (Backend::Rocm, missing.as_str(), LIBRARY, ErrorCode::InvalidRequest),
    ] {
        let path = test.add_script_beside(backend, script);
        let reason = format!("{} is not used, because it is not version", path.display());
        let error = test.ensure(backend).await.unwrap_err();
        let message = format!("{error:#}");
        assert!(message.starts_with(&reason) && message.contains(said), "{message}");
        assert_eq!(error.downcast::<JobError>().unwrap().code, code);
    }

    test.add_script_beside(Backend::Cuda, &missing);
    let look = Look { devices: devices_of(GTX_1080, false, 8, 16), failure: None };
    let error = test.builds.choose(&look, Some(Backend::Cuda), None).await.err().unwrap();
    assert!(error.message.contains("needs 8.0") && error.message.contains(LIBRARY), "{}", error.message);
    let Choice { device, passed, .. } = test.builds.choose(&look, None, None).await.unwrap();
    assert!(device.backend == Backend::Cpu && passed[0].contains(LIBRARY), "{passed:?}");
}

const RTX_3090: &str = "0, GPU-a, RTX 3090, 24576, 8.6\n";
const GTX_1080: &str = "0, GPU-b, GTX 1080, 8192, 6.1\n";
const BOTH: &str = "0, GPU-b, GTX 1080, 8192, 6.1\n1, GPU-a, RTX 3090, 24576, 8.6\n";

#[test]
fn a_worker_runs_on_what_was_asked_or_on_the_best_device_that_can() {
    use Backend::{Cpu, Cuda, Metal, Rocm};
    const MAC: Platform = Platform { os: "macos", arch: "aarch64", avx2: false };
    const ARM: Platform = Platform { os: "linux", arch: "aarch64", avx2: false };
    const NO_AVX2: Platform = Platform { avx2: false, ..LINUX };
    const OLD: &str = "GTX 1080: its compute capability is 6.1, the released cuda worker needs 8.0";
    const NEEDS_AVX2: &str = "CPU (8 cores): the released cpu worker needs a processor with AVX2 and FMA (most since \
        2013), which this one does not have. Build llm-worker-rbee-cpu on this machine and put it beside rbee-hive";
    let unknown = "0, GPU-c, T4, [N/A], [N/A]\n";
    // Cards, own builds, platform, asked backend and number; the device and what was passed over, or the error
    type Case<'a> = (&'a str, &'a [Backend], Platform, Option<Backend>, Option<u32>, Result<(Backend, u32, &'a str), &'a str>);
    let cases: &[Case] = &[
        (RTX_3090, &[], LINUX, None, None, Ok((Cuda, 0, ""))),
        (RTX_3090, &[], LINUX, Some(Cpu), None, Ok((Cpu, 0, ""))),
        ("", &[], LINUX, None, None, Ok((Cpu, 0, ""))),
        ("", &[], MAC, None, None, Ok((Metal, 0, ""))),
        ("", &[], MAC, Some(Cpu), None, Err("CPU (8 cores): no cpu worker is released for macos aarch64")),
        (GTX_1080, &[], LINUX, None, None, Ok((Cpu, 0, OLD))),
        (GTX_1080, &[], LINUX, Some(Cuda), None, Err(OLD)),
        (GTX_1080, &[], LINUX, None, Some(0), Err(OLD)),
        (GTX_1080, &[Cuda], LINUX, None, None, Ok((Cuda, 0, ""))),
        (GTX_1080, &[Cuda], LINUX, Some(Cuda), Some(0), Ok((Cuda, 0, ""))),
        (BOTH, &[], LINUX, None, None, Ok((Cuda, 1, OLD))),
        (BOTH, &[], LINUX, Some(Cuda), None, Ok((Cuda, 1, OLD))),
        (BOTH, &[], LINUX, Some(Cuda), Some(0), Err(OLD)),
        (BOTH, &[], LINUX, Some(Cuda), Some(1), Ok((Cuda, 1, ""))),
        (BOTH, &[], LINUX, Some(Cpu), Some(0), Ok((Cpu, 0, ""))),
        (unknown, &[], LINUX, Some(Cuda), None, Err("T4: its compute capability is unknown, the released cuda worker needs 8.0")),
        (RTX_3090, &[], ARM, None, None, Ok((Cpu, 0, "RTX 3090: no cuda worker is released for linux aarch64"))),
        ("", &[], NO_AVX2, None, None, Err(NEEDS_AVX2)),
        ("", &[Cpu], NO_AVX2, None, None, Ok((Cpu, 0, ""))),
        (RTX_3090, &[], NO_AVX2, None, None, Ok((Cuda, 0, ""))),
        ("", &[], ARM, None, None, Ok((Cpu, 0, ""))),
        (RTX_3090, &[], LINUX, None, Some(1), Err("This machine has no device 1")),
        (RTX_3090, &[], LINUX, Some(Cuda), Some(1), Err("This machine has no cuda device 1")),
        (RTX_3090, &[], LINUX, Some(Rocm), None, Err("This machine has no rocm device 0")),
    ];
    for (cards, own, platform, backend, index, expected) in cases {
        let look = Look { devices: devices_of(cards, *platform == MAC, 8, 16), failure: None };
        let own: Vec<_> = own.iter().map(|backend| (*backend, Ok("/beside".into()))).collect();
        let chosen = choose(&look, *backend, *index, &own, *platform);
        if let Ok(Choice { device, own: used, .. }) = &chosen {
            assert_eq!(used.is_some(), own.iter().any(|(backend, _)| *backend == device.backend));
        }
        let chosen = chosen.map(|it| (it.device.backend, it.device.index, it.passed.join("; ")));
        let expected = expected.map(|(backend, index, passed)| (backend, index, passed.to_string()));
        let expected = expected.map_err(|message| JobError::new(ErrorCode::InvalidRequest, message));
        assert_eq!(chosen, expected, "{cards:?} {own:?} {platform:?} {backend:?} {index:?}");
    }
}

#[test]
fn a_failure_of_nvidia_smi_is_told_where_a_card_is_missing() {
    let choose = |cards, backend, index| {
        let look = Look { devices: devices_of(cards, false, 8, 16), failure: Some("nvidia-smi failed: x".into()) };
        let chosen = choose(&look, backend, index, &Own::new(), LINUX);
        chosen.map(|it| (it.device.backend, it.passed.join("; "))).map_err(|error| error.message)
    };
    let missing = |device: &str| Err(format!("This machine has no {device}: nvidia-smi failed: x"));
    assert_eq!(choose("", Some(Backend::Cuda), None), missing("cuda device 0"));
    assert_eq!(choose(RTX_3090, Some(Backend::Cuda), Some(1)), missing("cuda device 1"));
    assert_eq!(choose("", None, None), Ok((Backend::Cpu, "nvidia-smi failed: x".into())));
    assert_eq!(choose("", Some(Backend::Cpu), None), Ok((Backend::Cpu, String::new())));
    assert_eq!(choose(RTX_3090, None, None), Ok((Backend::Cuda, String::new())));
}

#[tokio::test]
async fn a_device_tells_why_no_worker_runs_on_it() {
    let mut test = Test::new([]).await;
    let builds = Arc::get_mut(&mut test.builds).unwrap();
    builds.platform = Platform { os: "linux", arch: "aarch64", avx2: false };
    let devices = || devices_of(RTX_3090, false, 8, 16);
    let obstacles = |devices: Vec<Device>| devices.into_iter().map(|device| device.obstacle).collect::<Vec<_>>();
    let none = "no cuda worker is released for linux aarch64";
    assert_eq!(obstacles(test.builds.with_obstacles(devices()).await), [Some(none.into()), None]);

    // A program beside the hive is asked once, and again when it is another.
    let count = test.folder.path().join("count");
    let script = |version: &str| format!("echo x >> '{}'; echo 'llm-worker-rbee {version}'", count.display());
    let asked = || std::fs::read_to_string(&count).unwrap().lines().count();
    test.add_script_beside(Backend::Cuda, &script("9.9.9"));
    for _ in 0..3 {
        let told = obstacles(test.builds.with_obstacles(devices()).await);
        assert!(told[0].as_ref().unwrap().contains("It says: llm-worker-rbee 9.9.9"), "{told:?}");
    }
    assert_eq!(asked(), 1);
    test.add_script_beside(Backend::Cuda, &script(&worker_version(VERSION)));
    for _ in 0..3 {
        assert_eq!(obstacles(test.builds.with_obstacles(devices()).await), [None, None]);
    }
    assert_eq!(asked(), 2);
}

#[tokio::test]
async fn a_caller_that_goes_does_not_end_the_question_to_a_program() {
    let test = Test::new([]).await;
    let (count, go) = (test.folder.path().join("count"), test.folder.path().join("go"));
    let version = worker_version(VERSION);
    let script = format!(
        "echo x >> '{}'; until [ -e '{}' ]; do sleep 0.05; done; echo 'llm-worker-rbee {version}'",
        count.display(),
        go.display()
    );
    test.add_script_beside(Backend::Cuda, &script);
    let devices = || devices_of(GTX_1080, false, 8, 16);
    let mut changed = test.builds.changed.subscribe();
    assert!(timeout(Duration::from_millis(300), test.builds.with_obstacles(devices())).await.is_err());
    std::fs::write(&go, "").unwrap();
    timeout(Duration::from_secs(20), changed.changed()).await.unwrap().unwrap();
    assert_eq!(test.builds.with_obstacles(devices()).await[0].obstacle, None);
    assert_eq!(std::fs::read_to_string(&count).unwrap(), "x\n");
}

#[tokio::test(start_paused = true)]
async fn programs_that_hang_do_not_hold_up_a_request() {
    let test = Test::new([]).await;
    for backend in [Backend::Cpu, Backend::Cuda] {
        test.add_script_beside(backend, "exec sleep 60");
    }
    let since = Instant::now();
    let obstacle = async || {
        let told = test.builds.with_obstacles(devices_of(GTX_1080, false, 8, 16)).await;
        told[0].obstacle.clone().unwrap()
    };
    let told = obstacle().await;
    assert!(told.ends_with("has not told its version yet"), "{told}");
    assert_eq!(since.elapsed().as_secs(), REQUEST_LIMIT.as_secs());

    // Both are asked at the same time, and then not for a while.
    let answered = async {
        let mut changed = test.builds.changed.subscribe();
        while [Backend::Cpu, Backend::Cuda].into_iter().any(|backend| test.builds.is_due(backend)) {
            changed.changed().await.unwrap();
        }
    };
    timeout(Duration::from_secs(60), answered).await.unwrap();
    let told = obstacle().await;
    assert!(told.ends_with("It says: nothing"), "{told}");
    assert_eq!(since.elapsed().as_secs(), VERSION_LIMIT.as_secs());
    tokio::time::advance(REFUSAL_COUNTS).await;
    assert!(test.builds.is_due(Backend::Cuda));
}

#[test]
fn compute_capabilities_are_compared_as_numbers() {
    assert!(parse_compute("10.0") > parse_compute("8.0"));
    assert_eq!(parse_compute("[N/A]"), None);
}

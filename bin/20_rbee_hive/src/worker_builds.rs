//! The worker programs that this hive can start: those of its own version, built beside it or from its release

use crate::{devices::Look, download, VERSION};
use anyhow::{bail, ensure, Context, Result};
use flate2::read::GzDecoder;
use rbee_contract::{
    worker_version, Backend, Build, Device, DeviceType, ErrorCode, InstalledWorker, JobError, WorkerKind,
    RELEASED_BUILDS,
};
use rbee_daemon::Source;
use rbee_jobs::{hex, JobCtx};
use reqwest::{Response, StatusCode};
use sha2::{Digest, Sha256};
use std::collections::HashMap;
use std::fs::{File, OpenOptions, Permissions};
use std::io::{self, Read, Seek};
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::process::Command;
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::{timeout, Instant};

const SUMS: &str = "SHA256SUMS";
/// How long a program may take to tell its version
const VERSION_LIMIT: Duration = Duration::from_secs(10);
/// How long a request waits for the programs beside the hive. Together with the wait for nvidia-smi it is less than any
/// caller of the hive waits for an answer.
const REQUEST_LIMIT: Duration = Duration::from_secs(2);
/// How long a program that is not used is not asked again. What it lacks, such as a library, can come without a change
/// of its file.
const REFUSAL_COUNTS: Duration = Duration::from_secs(60);

/// What this machine is, for the choice of a released program
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Platform {
    /// Named as in `std::env::consts`
    pub(crate) os: &'static str,
    /// Named as in `std::env::consts`
    pub(crate) arch: &'static str,
    /// The processor has AVX2 and FMA
    pub(crate) avx2: bool,
}

impl Platform {
    fn of_this_machine() -> Self {
        #[cfg(target_arch = "x86_64")]
        let avx2 = std::arch::is_x86_feature_detected!("avx2") && std::arch::is_x86_feature_detected!("fma");
        #[cfg(not(target_arch = "x86_64"))]
        let avx2 = false;
        Self { os: std::env::consts::OS, arch: std::env::consts::ARCH, avx2 }
    }
}

/// The backends with a program beside the hive: the program, or why it is not used
type Own = Vec<(Backend, Result<PathBuf, String>)>;

/// Changes with each change of a file: its inode and when that changed. A copy can keep the time of its source.
type Stamp = (u64, i64, i64);

fn stamp(path: &Path) -> Option<Stamp> {
    let file = path.metadata().ok().filter(|file| file.is_file())?;
    Some((file.ino(), file.ctime(), file.ctime_nsec()))
}

/// What came of asking a program beside the hive for its version
pub(crate) struct Asked {
    backend: Backend,
    file: Stamp,
    at: Instant,
    /// The program, or why it is not used
    own: Result<PathBuf, String>,
}

/// What a worker is started on and with
pub(crate) struct Choice {
    pub(crate) device: Device,
    /// Why better devices were passed over
    pub(crate) passed: Vec<String>,
    /// The program beside the hive for it, if there is one, or why that is not used
    pub(crate) own: Option<Result<PathBuf, String>>,
}

pub(crate) struct WorkerBuilds {
    /// Folder of the hive's own program
    pub(crate) beside: PathBuf,
    /// Has a folder for each version
    pub(crate) folder: PathBuf,
    /// Address of the files of the release, without a slash at the end
    pub(crate) release_url: String,
    pub(crate) platform: Platform,
    /// The hive's LD_LIBRARY_PATH
    pub(crate) library_path: String,
    pub(crate) http: reqwest::Client,
    /// One for each program file: who holds it may change the file
    pub(crate) locks: Mutex<HashMap<PathBuf, Arc<tokio::sync::Mutex<()>>>>,
    /// The last answer of each worker program beside the hive
    pub(crate) asked: Mutex<Vec<Asked>>,
    /// Locked while they are asked for a request, so that one answer is for all who wait
    pub(crate) asking: tokio::sync::Mutex<()>,
    /// Tells of each change of what `installed` and `with_obstacles` give, and sometimes more
    pub(crate) changed: watch::Sender<()>,
}

impl WorkerBuilds {
    pub(crate) fn new(source: &Source) -> Result<Self> {
        let program = std::env::current_exe().context("Could not find the program of this hive")?;
        let release_url = match source.get("RBEE_RELEASE_URL") {
            Some(url) => url.trim_end_matches('/').to_string(),
            None => format!("https://github.com/rbee-stream/rbee/releases/download/v{VERSION}"),
        };
        Ok(Self {
            beside: program.parent().context("The program of this hive is in no folder")?.to_path_buf(),
            folder: source.data_dir.join("workers"),
            release_url,
            platform: Platform::of_this_machine(),
            library_path: source.get("LD_LIBRARY_PATH").unwrap_or_default().to_string(),
            http: download::client().build()?,
            locks: Mutex::default(),
            asked: Mutex::default(),
            asking: Default::default(),
            changed: watch::Sender::default(),
        })
    }

    /// The device and the program for a worker. See [`choose`].
    pub(crate) async fn choose(
        &self,
        look: &Look,
        backend: Option<Backend>,
        index: Option<u32>,
    ) -> Result<Choice, JobError> {
        let possible = |candidate: &Backend| {
            backend.is_none_or(|backend| backend == *candidate)
                && look.devices.iter().any(|device| device.backend == *candidate)
        };
        let mut own = Own::new();
        for candidate in Backend::ALL.into_iter().filter(possible) {
            let Some(asked) = self.ask(WorkerKind::Llm, candidate).await else { continue };
            own.push((candidate, asked.own.clone()));
            self.keep(asked);
        }
        self.changed.send_replace(());
        choose(look, backend, index, &own, self.platform)
    }

    /// The devices, each with the reason why no worker runs on it. Asks a program beside the hive only when it is new.
    /// `changed` tells when one has answered that this did not wait for.
    pub(crate) async fn with_obstacles(self: &Arc<Self>, mut devices: Vec<Device>) -> Vec<Device> {
        let mut backends = Backend::ALL.to_vec();
        backends.retain(|backend| devices.iter().any(|device| device.backend == *backend));
        if backends.iter().any(|backend| self.is_due(*backend)) {
            // A task of its own, so that a caller that goes does not end the look of the others.
            let look = tokio::spawn(self.clone().ask_due(backends.clone()));
            let _ = timeout(REQUEST_LIMIT, look).await;
        }
        let own: Own = backends.into_iter().filter_map(|backend| Some((backend, self.known(backend)?))).collect();
        for device in &mut devices {
            device.obstacle = obstacle(device, &own, self.platform);
        }
        devices
    }

    /// Whether the program beside the hive for this backend is there and has to be asked
    fn is_due(&self, backend: Backend) -> bool {
        let Some(file) = stamp(&self.beside(WorkerKind::Llm, backend)) else { return false };
        let counts = |asked: &Asked| {
            (asked.backend, asked.file) == (backend, file) && (asked.own.is_ok() || asked.at.elapsed() < REFUSAL_COUNTS)
        };
        !self.asked().iter().any(counts)
    }

    async fn ask_due(self: Arc<Self>, backends: Vec<Backend>) {
        let _one = self.asking.lock().await;
        let mut programs = JoinSet::new();
        for backend in backends.into_iter().filter(|backend| self.is_due(*backend)) {
            let this = self.clone();
            programs.spawn(async move { this.ask(WorkerKind::Llm, backend).await });
        }
        while let Some(asked) = programs.join_next().await {
            if let Some(asked) = asked.expect("a question does not panic") {
                self.keep(asked);
                self.changed.send_replace(());
            }
        }
    }

    /// The program beside the hive for this backend, if there is one, or why it is not used, without asking it
    fn known(&self, backend: Backend) -> Option<Result<PathBuf, String>> {
        let path = self.beside(WorkerKind::Llm, backend);
        let file = stamp(&path)?;
        let asked = self.asked();
        let last = asked.iter().find(|asked| (asked.backend, asked.file) == (backend, file));
        let not_yet = || Err(format!("{} has not told its version yet", path.display()));
        Some(last.map_or_else(not_yet, |asked| asked.own.clone()))
    }

    fn keep(&self, new: Asked) {
        let mut asked = self.asked();
        asked.retain(|old| old.backend != new.backend);
        asked.push(new);
    }

    fn asked(&self) -> MutexGuard<'_, Vec<Asked>> {
        self.asked.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The program of a worker, downloaded first when this machine has none.
    pub(crate) async fn ensure(&self, kind: WorkerKind, backend: Backend, job: &JobCtx) -> Result<PathBuf> {
        let own = self.ask(kind, backend).await.map(|asked| asked.own);
        self.or_released(own, kind, backend, job).await
    }

    /// The program beside the hive, or the released one when that is not there or not used
    pub(crate) async fn or_released(
        &self,
        own: Option<Result<PathBuf, String>>,
        kind: WorkerKind,
        backend: Backend,
        job: &JobCtx,
    ) -> Result<PathBuf> {
        match own {
            Some(Ok(program)) => Ok(program),
            Some(Err(reason)) => self.released(kind, backend, job).await.context(reason),
            None => self.released(kind, backend, job).await,
        }
    }

    /// The program of the release, downloaded when it is not here yet
    async fn released(&self, kind: WorkerKind, backend: Backend, job: &JobCtx) -> Result<PathBuf> {
        let build = released(kind, backend, self.platform)
            .map_err(|reason| JobError::new(ErrorCode::InvalidRequest, reason))?;
        let path = self.path(kind, backend);
        let lock = self.lock(&path);
        let _lock = job.cancel.run_until_cancelled(lock.lock()).await.context("Cancelled")?;
        if !path.is_file() {
            let done = self.install(build, &path, job).await;
            done.with_context(|| format!("Could not install the {backend} worker"))?;
            self.changed.send_replace(());
            self.remove_other_versions();
        }
        Ok(path)
    }

    /// The programs that were downloaded for this version
    pub(crate) fn installed(&self) -> Vec<InstalledWorker> {
        let all = WorkerKind::ALL.into_iter().flat_map(|kind| Backend::ALL.map(|backend| (kind, backend)));
        all.filter_map(|(kind, backend)| describe(kind, backend, &self.path(kind, backend)).ok()).collect()
    }

    /// Remove a program that was downloaded. `user` tells which worker uses the file.
    pub(crate) fn remove(
        &self,
        kind: WorkerKind,
        backend: Backend,
        user: impl FnOnce(&Path) -> Option<String>,
    ) -> Result<()> {
        let conflict = |message| Err(JobError::new(ErrorCode::Conflict, message).into());
        let path = self.path(kind, backend);
        let lock = self.lock(&path);
        let Ok(_lock) = lock.try_lock() else {
            return conflict(format!("The {backend} worker is being installed"));
        };
        if !path.is_file() {
            let message = format!("No {backend} worker is installed on this machine");
            return Err(JobError::new(ErrorCode::NotFound, message).into());
        }
        if let Some(id) = user(&path) {
            return conflict(format!("Worker '{id}' uses the {backend} program. Stop it first"));
        }
        std::fs::remove_file(&path).with_context(|| format!("Could not remove {}", path.display()))?;
        self.changed.send_replace(());
        Ok(())
    }

    /// Where a program that was built on this machine is
    fn beside(&self, kind: WorkerKind, backend: Backend) -> PathBuf {
        self.beside.join(kind.program(backend))
    }

    fn path(&self, kind: WorkerKind, backend: Backend) -> PathBuf {
        self.folder.join(VERSION).join(kind.program(backend))
    }

    fn lock(&self, path: &Path) -> Arc<tokio::sync::Mutex<()>> {
        let mut locks = self.locks.lock().unwrap_or_else(PoisonError::into_inner);
        locks.entry(path.to_path_buf()).or_default().clone()
    }

    /// Ask the program beside the hive for its version, if there is one. It must be of the same version: a build of the
    /// same source.
    async fn ask(&self, kind: WorkerKind, backend: Backend) -> Option<Asked> {
        let path = self.beside(kind, backend);
        let (file, at) = (stamp(&path)?, Instant::now());
        let mut command = Command::new(&path);
        command.arg("--version").stdin(Stdio::null()).kill_on_drop(true);
        command.envs(libraries(backend, &self.library_path));
        let said = match timeout(VERSION_LIMIT, command.output()).await {
            Ok(Ok(output)) if output.status.success() => String::from_utf8_lossy(&output.stdout).trim().to_string(),
            Ok(Ok(output)) => match String::from_utf8_lossy(&output.stderr).trim() {
                "" => output.status.to_string(),
                error => error.to_string(),
            },
            Ok(Err(error)) => error.to_string(),
            Err(_) => "nothing".into(),
        };
        let expected = worker_version(VERSION);
        if said.ends_with(&format!(" {expected}")) {
            return Some(Asked { backend, file, at, own: Ok(path) });
        }
        let reason = format!("{} is not used, because it is not version {expected}. It says: {said}", path.display());
        tracing::warn!("{reason}");
        Some(Asked { backend, file, at, own: Err(reason) })
    }

    async fn install(&self, build: &Build, path: &Path, job: &JobCtx) -> Result<()> {
        let name = build.archive();
        job.progress(format!("Installing the {} worker", build.backend));
        let mut sums = Vec::new();
        download::save(self.get(SUMS, build, job).await?, &mut sums, SUMS, job).await?;
        let sums = String::from_utf8_lossy(&sums).into_owned();
        let sum = sum_of(&name, &sums).with_context(|| format!("{SUMS} does not list {name}"))?.to_string();

        let answer = self.get(&name, build, job).await?;
        std::fs::create_dir_all(path.parent().expect("it is in a folder"))?;
        let archive = Temporary(path.with_added_extension("tar.gz"));
        let mut file = tokio::fs::File::create(&archive.0).await?;
        download::save(answer, &mut file, &name, job).await?;
        drop(file);

        let program = path.file_name().expect("it is a file").to_owned();
        let new = Temporary(path.with_added_extension("new"));
        let new = tokio::task::spawn_blocking(move || {
            unpack(&archive.0, &sum, Path::new(&program), &new.0).with_context(|| format!("Refused {name}"))?;
            anyhow::Ok(new)
        });
        let new = new.await??;
        ensure!(!job.cancel.is_cancelled(), "Cancelled");
        std::fs::rename(&new.0, path).with_context(|| format!("Could not write {}", path.display()))
    }

    /// The answer for a file of the release that has `build`
    async fn get(&self, name: &str, build: &Build, job: &JobCtx) -> Result<Response> {
        let url = format!("{}/{name}", self.release_url);
        let answer = download::send(self.http.get(&url), job).await?;
        if answer.status() == StatusCode::NOT_FOUND {
            let program = build.kind.program(build.backend);
            let message = format!(
                "There is no {url}. A development version has no release: \
                 build {program} into {}, the folder of this hive",
                self.beside.display()
            );
            return Err(JobError::new(ErrorCode::NotFound, message).into());
        }
        if !answer.status().is_success() {
            let message = format!("{url} answered {}", answer.status());
            return Err(JobError::new(ErrorCode::Unavailable, message).into());
        }
        Ok(answer)
    }

    fn remove_other_versions(&self) {
        for entry in std::fs::read_dir(&self.folder).into_iter().flatten().flatten() {
            if entry.file_name() == VERSION || !entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                continue;
            }
            if let Err(error) = std::fs::remove_dir_all(entry.path()) {
                tracing::warn!("Could not remove {}: {error}", entry.path().display());
            }
        }
    }
}

/// A file that is removed when this ends, unless it got another name
struct Temporary(PathBuf);

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// The program of a worker as the client sees it
pub(crate) fn describe(kind: WorkerKind, backend: Backend, path: &Path) -> io::Result<InstalledWorker> {
    let size = path.metadata()?.len();
    Ok(InstalledWorker { kind, backend, version: VERSION.into(), size, path: path.display().to_string() })
}

/// What a worker for `backend` needs in its environment to find its libraries
pub(crate) fn libraries(backend: Backend, library_path: &str) -> Option<(&'static str, String)> {
    let known = ["/usr/local/cuda/lib64", "/opt/cuda/lib64"].into_iter().filter(|path| Path::new(path).is_dir());
    let all: Vec<&str> = library_path.split(':').filter(|path| !path.is_empty()).chain(known).collect();
    (backend == Backend::Cuda).then(|| ("LD_LIBRARY_PATH", all.join(":")))
}

/// The released worker for this machine, or why it has none
fn released(kind: WorkerKind, backend: Backend, machine: Platform) -> Result<&'static Build, String> {
    let Platform { os, arch, avx2 } = machine;
    let wanted = (kind, backend, os, arch);
    let build = RELEASED_BUILDS
        .iter()
        .find(|build| (build.kind, build.backend, build.os, build.arch) == wanted)
        .ok_or_else(|| format!("no {backend} worker is released for {os} {arch}"))?;
    if build.avx2 && !avx2 {
        return Err(format!(
            "the released {backend} worker needs a processor with AVX2 and FMA (most since 2013), which this one does \
             not have. Build {} on this machine and put it beside rbee-hive",
            kind.program(backend)
        ));
    }
    Ok(build)
}

/// The first device that is what the request asks for and has a worker that runs on it: one built beside the hive, or
/// a released one. Also tells why each device before it was passed over, and that cards could be missing. Only the first
/// device with the number that a request names is meant.
fn choose(
    look: &Look,
    backend: Option<Backend>,
    index: Option<u32>,
    own: &Own,
    platform: Platform,
) -> Result<Choice, JobError> {
    let Look { devices, failure } = look;
    let invalid = |message| Err(JobError::new(ErrorCode::InvalidRequest, message));
    let asked = devices.iter().filter(|device| {
        backend.is_none_or(|backend| device.backend == backend) && index.is_none_or(|index| device.index == index)
    });
    let mut asked = asked.take(if index.is_some() { 1 } else { usize::MAX }).peekable();
    // What nvidia-smi did not tell is no reason for a request that is only for a CPU.
    let failure = failure.as_ref().filter(|_| backend != Some(Backend::Cpu));
    if asked.peek().is_none() {
        let backend = backend.map(|backend| format!("{backend} ")).unwrap_or_default();
        let failure = failure.map(|failure| format!(": {failure}")).unwrap_or_default();
        return invalid(format!("This machine has no {backend}device {}{failure}", index.unwrap_or(0)));
    }
    let no_gpu = devices.iter().all(|device| device.device_type == DeviceType::Cpu);
    let mut passed: Vec<String> = failure.filter(|_| no_gpu).cloned().into_iter().collect();
    for device in asked {
        match obstacle(device, own, platform) {
            None => {
                let own = own.iter().find(|(backend, _)| *backend == device.backend).map(|(_, own)| own.clone());
                return Ok(Choice { device: device.clone(), passed, own });
            }
            Some(reason) => passed.push(format!("{}: {reason}", device.name)),
        }
    }
    invalid(passed.join("; "))
}

/// Why no worker runs on this device
fn obstacle(device: &Device, own: &Own, platform: Platform) -> Option<String> {
    let Device { backend, compute_capability, .. } = device;
    let not_used = match own.iter().find(|(built, _)| built == backend) {
        Some((_, Ok(_))) => return None,
        Some((_, Err(reason))) => format!(", and {reason}"),
        None => String::new(),
    };
    let build = match released(WorkerKind::Llm, *backend, platform) {
        Ok(build) => build,
        Err(reason) => return Some(format!("{reason}{not_used}")),
    };
    let (major, minor) = build.min_compute?;
    let found = compute_capability.as_deref();
    if found.and_then(parse_compute).is_some_and(|compute| compute >= (major, minor)) {
        return None;
    }
    let found = found.unwrap_or("unknown");
    Some(format!("its compute capability is {found}, the released {backend} worker needs {major}.{minor}{not_used}"))
}

/// "8.6"
fn parse_compute(text: &str) -> Option<(u8, u8)> {
    let (major, minor) = text.split_once('.')?;
    Some((major.parse().ok()?, minor.parse().ok()?))
}

/// The hash of the file `name` in the output of sha256sum
fn sum_of<'a>(name: &str, sums: &'a str) -> Option<&'a str> {
    sums.lines().filter_map(|line| line.split_once(char::is_whitespace)).find_map(|(sum, file)| {
        // A star is the mark of a file that was read as binary.
        (file.trim_start().trim_start_matches('*') == name).then_some(sum)
    })
}

/// Take `program` out of an archive that has the SHA-256 `sum`, to the file `to`.
fn unpack(archive: &Path, sum: &str, program: &Path, to: &Path) -> Result<()> {
    let mut archive = File::open(archive)?;
    let mut hash = Sha256::new();
    let mut part = vec![0; 1 << 16];
    loop {
        match archive.read(&mut part)? {
            0 => break,
            length => hash.update(&part[..length]),
        }
    }
    let found = hex(hash.finalize());
    ensure!(found.eq_ignore_ascii_case(sum), "its SHA-256 is {found} and not {sum}");
    archive.rewind()?;

    let mut unpacked = false;
    for entry in tar::Archive::new(GzDecoder::new(archive)).entries()? {
        let mut entry = entry?;
        let path = entry.path()?.into_owned();
        if !path.components().all(|part| matches!(part, Component::Normal(_) | Component::CurDir)) {
            bail!("it has a file with the name '{}'", path.display());
        }
        if path.strip_prefix(".").unwrap_or(&path) == program && entry.header().entry_type().is_file() {
            let mut file = OpenOptions::new().write(true).create(true).truncate(true).mode(0o755).open(to)?;
            io::copy(&mut entry, &mut file)?;
            file.set_permissions(Permissions::from_mode(0o755))?;
            file.sync_all()?;
            unpacked = true;
        }
    }
    ensure!(unpacked, "it has no {}", program.display());
    Ok(())
}

#[cfg(test)]
mod tests;

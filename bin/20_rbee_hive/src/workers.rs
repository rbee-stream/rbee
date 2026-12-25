//! The workers that run: each is a child process of this hive, with one record and one task that owns it from start to
//! end. They end with the hive, and the next one starts them again.

use crate::devices::{Devices, Look};
use crate::models::Models;
use crate::worker_builds::{self, Choice, WorkerBuilds};
use anyhow::{bail, Context, Result};
use nix::sys::signal::{kill, Signal};
use nix::unistd::Pid;
use rbee_contract::{
    Backend, Device, ErrorCode, InferRequest, InstalledWorker, InstalledWorkers, JobError, WorkerHealth, WorkerInfo,
    WorkerKind, WorkerRequest, WorkerSpawned, WorkerState, EXIT_PORT_TAKEN, LAST_ANSWER,
};
use rbee_daemon::{read_kept, write_private, Source};
use rbee_jobs::{new_secret, JobClient, JobCtx, Jobs, Policy};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs::File;
use std::io::{ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::process::{Child, Command};
use tokio::sync::watch;
use tokio::time::{sleep, timeout, Instant};
use tokio_util::sync::CancellationToken;

/// How often a worker may find its port taken
const PORT_TRIES: u32 = 3;
const LOG_LINES: usize = 20;
/// For how many pauses a worker of the last hive looks for its card. With those of [`LIMITS`] that is three minutes.
const CARD_PAUSES: u32 = 12;

#[derive(Clone, Copy)]
struct Limits {
    /// Between two looks at a worker that loads its model
    look_starting: Duration,
    /// Between two looks at a worker that is ready
    look_ready: Duration,
    /// How long the work of a worker may get no step further
    stuck: Duration,
    /// How long a stopped worker may go on
    stop: Duration,
    /// Between two messages that a worker still loads
    still: Duration,
    /// Between two looks for a card that is not there yet
    card: Duration,
}

const LIMITS: Limits = Limits {
    look_starting: Duration::from_millis(500),
    look_ready: Duration::from_secs(5),
    stuck: Duration::from_secs(3 * 60),
    stop: LAST_ANSWER.saturating_add(Duration::from_secs(5)),
    still: Duration::from_secs(10),
    card: Duration::from_secs(15),
};
/// How much longer a stop of all workers waits for them, when even their kill takes time
const KILL_TIME: Duration = Duration::from_secs(3);

/// The settings of the hive that are for its workers
pub(crate) struct WorkerSettings {
    /// The hive's PATH, where nvidia-smi can be
    pub(crate) path: String,
    /// The hive's RUST_LOG, which can be in its file
    pub(crate) log: Option<String>,
}

impl WorkerSettings {
    pub(crate) fn read(source: &Source) -> Self {
        Self {
            path: source.get("PATH").unwrap_or_default().to_string(),
            log: source.get("RUST_LOG").map(str::to_string),
        }
    }
}

/// What a worker is for
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Spec {
    /// Id of the model
    model: String,
    backend: Backend,
    device: u32,
    /// The most tokens that the user asked for
    #[serde(default, skip_serializing_if = "Option::is_none")]
    context: Option<u32>,
}

#[derive(Clone)]
struct Worker {
    info: WorkerInfo,
    context: Option<u32>,
    /// It is in the list of workers that the next hive starts
    listed: bool,
    /// Cancels the job that starts it
    start: CancellationToken,
    /// Ends its process
    stop: CancellationToken,
    /// The file that it runs, once that is known
    program: Option<PathBuf>,
    /// Where it answers, once it has a process
    address: Option<Address>,
}

#[derive(Clone)]
struct Address {
    url: String,
    token: String,
}

impl Worker {
    fn spec(&self) -> Spec {
        let WorkerInfo { model, backend, device, .. } = &self.info;
        Spec { model: model.clone(), backend: *backend, device: *device, context: self.context }
    }

    fn runs(&self) -> bool {
        self.info.state != WorkerState::Failed
    }
}

fn find<'a>(workers: &'a [Worker], id: &str) -> Option<&'a Worker> {
    workers.iter().find(|worker| worker.info.id == id)
}

/// running-workers.json: the workers that the user started and did not stop
struct List {
    path: PathBuf,
    specs: Vec<Spec>,
}

impl List {
    fn read(path: PathBuf) -> Result<Self> {
        Ok(Self { specs: read_kept(&path)?.unwrap_or_default(), path })
    }

    fn add(&mut self, spec: Spec) -> Result<()> {
        self.specs.push(spec);
        self.write()
    }

    fn remove(&mut self, spec: &Spec) -> Result<()> {
        if let Some(at) = self.specs.iter().position(|listed| listed == spec) {
            self.specs.remove(at);
        }
        self.write()
    }

    fn replace(&mut self, old: &Spec, new: Spec) -> Result<()> {
        if let Some(listed) = self.specs.iter_mut().find(|listed| *listed == old) {
            *listed = new;
        }
        self.write()
    }

    fn write(&self) -> Result<()> {
        write_private(&self.path, &serde_json::to_string_pretty(&self.specs)?)
    }
}

/// How to start a worker
struct Launch {
    program: PathBuf,
    model: String,
    model_path: PathBuf,
    /// The number of the device as the worker sees it
    device: u32,
    context: Option<u32>,
    env: Vec<(&'static str, String)>,
}

enum End {
    Stopped,
    PortTaken,
    Failed(String),
}

/// The workers of this hive
#[derive(Clone)]
pub(crate) struct Workers {
    table: watch::Sender<Vec<Worker>>,
    /// Lock it before a change of `table` that goes with one of the list
    list: Arc<Mutex<List>>,
    devices: Arc<Devices>,
    models: Models,
    builds: Arc<WorkerBuilds>,
    settings: Arc<WorkerSettings>,
    logs: PathBuf,
    http: reqwest::Client,
    limits: Limits,
}

impl Workers {
    /// The workers of a hive that keeps its list and their logs in `state_dir`. None runs yet.
    pub(crate) fn new(
        state_dir: &Path,
        models: Models,
        builds: WorkerBuilds,
        settings: WorkerSettings,
    ) -> Result<Self> {
        let list = List::read(state_dir.join("running-workers.json"))?;
        let logs = state_dir.join("workers");
        // The ids in there are of workers that ended with the last hive.
        if let Err(error) = std::fs::remove_dir_all(&logs) {
            anyhow::ensure!(error.kind() == ErrorKind::NotFound, "Could not empty {}: {error}", logs.display());
        }
        std::fs::create_dir_all(&logs).with_context(|| logs.display().to_string())?;
        Ok(Self {
            table: watch::Sender::new(Vec::new()),
            list: Arc::new(Mutex::new(list)),
            devices: Arc::new(Devices::new(settings.path.clone())),
            models,
            builds: Arc::new(builds),
            settings: Arc::new(settings),
            logs,
            http: JobClient::http(),
            limits: LIMITS,
        })
    }

    pub(crate) async fn devices(&self) -> Vec<Device> {
        let devices = self.devices.all().await.devices;
        self.with_obstacles(devices).await
    }

    /// The devices, each with the reason why no worker runs on it
    pub(crate) async fn with_obstacles(&self, devices: Vec<Device>) -> Vec<Device> {
        self.builds.with_obstacles(devices).await
    }

    /// Tells of each change of the workers, their programs and the devices, and sometimes more
    pub(crate) fn changes(&self) -> Changes {
        let (devices, programs) = (self.devices.last(), self.builds.changed.subscribe());
        Changes { table: self.table.subscribe(), devices, programs }
    }

    /// Start a worker that serves `model`, installing its program first when this machine has none. Returns when it is
    /// ready. When the job is cancelled, its process has ended before this returns.
    pub(crate) async fn spawn(
        &self,
        model: &str,
        backend: Option<Backend>,
        device: Option<u32>,
        context: Option<u32>,
        job: &JobCtx,
    ) -> Result<WorkerSpawned> {
        if context.is_some_and(|context| context < 2) {
            bail!(JobError::new(ErrorCode::InvalidRequest, "A context has room for at least 2 tokens"));
        }
        let choice = self.builds.choose(&self.devices.all().await, backend, device).await?;
        if !choice.passed.is_empty() {
            job.progress(choice.passed.join("; "));
        }
        let model = self.models.find(model)?.id;
        let spec = Spec { model, backend: choice.device.backend, device: choice.device.index, context };
        self.start(spec, Some(choice), job).await
    }

    /// Download the program for this backend, unless this machine has it.
    pub(crate) async fn install(&self, backend: Backend, job: &JobCtx) -> Result<InstalledWorker> {
        let path = self.builds.ensure(WorkerKind::Llm, backend, job).await?;
        Ok(worker_builds::describe(WorkerKind::Llm, backend, &path)?)
    }

    pub(crate) fn installed(&self) -> InstalledWorkers {
        InstalledWorkers { workers: self.builds.installed() }
    }

    /// Remove the program for this backend that was downloaded.
    pub(crate) fn uninstall(&self, backend: Backend) -> Result<()> {
        self.builds.remove(WorkerKind::Llm, backend, |path| {
            let table = self.table.borrow();
            // One without a program yet may be about to get this one.
            let uses = |worker: &&Worker| {
                let this = worker.program.as_deref().is_none_or(|used| used == path);
                worker.runs() && worker.info.backend == backend && this
            };
            table.iter().find(uses).map(|worker| worker.info.id.clone())
        })
    }

    /// Ids of the workers that serve this model or will
    pub(crate) fn users_of(&self, model: &str) -> Vec<String> {
        let table = self.table.borrow();
        let uses = |worker: &&Worker| worker.runs() && worker.info.model == model;
        table.iter().filter(uses).map(|worker| worker.info.id.clone()).collect()
    }

    /// Start the workers of the list, each in its own job.
    pub(crate) fn restore(&self, jobs: &Jobs) {
        for spec in self.list().specs.clone() {
            let workers = self.clone();
            // Refused only when the hive already stops
            let _ = jobs.start(Policy::ToEnd, |job| async move { workers.start(spec, None, &job).await });
        }
    }

    /// Stop a worker and wait until its process has ended, or take one that failed off the list.
    pub(crate) async fn stop(&self, id: &str) -> Result<()> {
        let saved = self.begin_stop(id)?;
        self.until_ended(id).await;
        saved
    }

    /// Stop all workers. The next hive starts them again.
    pub(crate) async fn shutdown(self) {
        self.table.send_modify(|workers| {
            for worker in workers.iter_mut().filter(|worker| worker.runs()) {
                worker.info.state = WorkerState::Stopping;
                worker.stop.cancel();
            }
        });
        let mut table = self.table.subscribe();
        let ended = table.wait_for(|workers| !workers.iter().any(Worker::runs));
        if timeout(self.limits.stop + KILL_TIME, ended).await.is_err() {
            tracing::warn!("Some workers did not end in time");
        }
    }

    /// Let a worker answer.
    pub(crate) async fn infer(&self, id: &str, request: InferRequest, job: &JobCtx) -> Result<Value> {
        let (worker, _active) = self.begin_answer(id)?;
        // The worker is told to stop together with this hive, and then lets its running answer go on for a while.
        worker.start(&WorkerRequest::Infer(request)).await?.relay(job).await
    }

    fn begin_answer(&self, id: &str) -> Result<(JobClient, Active)> {
        // It was there when the queen chose it, and another worker can answer.
        let mut found = Err(JobError::new(ErrorCode::Unavailable, unknown(id).message));
        self.table.send_if_modified(|workers| {
            let Some(worker) = workers.iter_mut().find(|worker| worker.info.id == id) else { return false };
            let ready = worker.address.clone().filter(|_| worker.info.state == WorkerState::Ready);
            if let Some(address) = ready {
                worker.info.active += 1;
                found = Ok((address, worker.info.backend));
                return true;
            }
            let state = match worker.info.state {
                WorkerState::Starting => "is still starting",
                WorkerState::Ready | WorkerState::Stopping => "is stopping",
                WorkerState::Failed => "has failed",
            };
            found = Err(JobError::new(ErrorCode::Unavailable, format!("Worker '{id}' {state}")));
            false
        });
        let (Address { url, token }, backend) = found?;
        let client = JobClient {
            http: self.http.clone(),
            base_url: url,
            token: Some(token),
            name: format!("worker '{id}'"),
            update: format!("rbee worker install {backend}, and start it again"),
        };
        Ok((client, Active { workers: self.clone(), id: id.to_string() }))
    }

    fn list(&self) -> MutexGuard<'_, List> {
        self.list.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Change the record of a worker, if it still has one.
    fn change(&self, id: &str, change: impl FnOnce(&mut Worker)) {
        self.table.send_if_modified(|workers| {
            let worker = workers.iter_mut().find(|worker| worker.info.id == id);
            worker.map(change).is_some()
        });
    }

    /// Wait until a worker has no process any more.
    async fn until_ended(&self, id: &str) {
        let mut table = self.table.subscribe();
        let _ = table.wait_for(|workers| !find(workers, id).is_some_and(Worker::runs)).await;
    }

    /// Wait until a worker is ready, or else for the reason why it will not be.
    async fn until_started(&self, id: &str) -> Option<String> {
        let mut table = self.table.subscribe();
        let state = |workers: &[Worker]| find(workers, id).map(|worker| worker.info.state);
        let settled = |workers: &Vec<Worker>| {
            !matches!(state(workers), Some(WorkerState::Starting | WorkerState::Stopping))
        };
        let workers = table.wait_for(settled).await.expect("this holds the sender");
        if state(&workers) == Some(WorkerState::Ready) {
            return None;
        }
        let reason = find(&workers, id).and_then(|worker| worker.info.reason.clone());
        Some(reason.unwrap_or_else(|| "it was stopped".into()))
    }

    /// Start a worker on what was chosen for it. One of the last hive has no choice yet, and is in the list.
    async fn start(&self, spec: Spec, choice: Option<Choice>, job: &JobCtx) -> Result<WorkerSpawned> {
        let (id, listed, stop) = self.register(&spec, choice.is_none(), job);
        match self.prepare(&spec, choice, job).await {
            _ if job.cancel.is_cancelled() => self.end(&id, None),
            Ok(launch) => {
                self.change(&id, |worker| worker.program = Some(launch.program.clone()));
                drop(tokio::spawn(self.clone().supervise(id.clone(), launch, stop.clone())));
            }
            Err(error) => {
                self.end(&id, Some(format!("{error:#}")));
                return Err(error);
            }
        }

        loop {
            tokio::select! {
                biased;
                _ = job.cancel.cancelled() => {
                    if listed || job.is_stopping() {
                        stop.cancel();
                    } else {
                        // Gone when it has ended already
                        let _ = self.begin_stop(&id);
                    }
                    self.until_ended(&id).await;
                    bail!("Cancelled");
                }
                failure = self.until_started(&id) => match failure {
                    None => return Ok(WorkerSpawned { worker_id: id }),
                    Some(reason) => bail!("Worker '{id}' did not start: {reason}"),
                },
                _ = sleep(self.limits.still) => job.progress(format!("Worker '{id}' is still loading '{}'", spec.model)),
            }
        }
    }

    /// Give a worker its record. One that is not in the list takes the place of one that failed with the same model on
    /// the same device, also in the list. Returns its id, whether it is in the list, and what stops it.
    fn register(&self, spec: &Spec, mut listed: bool, job: &JobCtx) -> (String, bool, CancellationToken) {
        let stop = CancellationToken::new();
        let mut id = String::new();
        let mut list = self.list();
        let mut replaced = None;
        self.table.send_modify(|workers| {
            if !listed {
                // The user can ask for another context because the last one was too large.
                let same = |worker: &Worker| Spec { context: spec.context, ..worker.spec() } == *spec;
                let failed = workers.iter().enumerate().filter(|(_, worker)| !worker.runs() && same(worker));
                let nearest = failed.min_by_key(|(_, worker)| worker.context != spec.context).map(|(at, _)| at);
                replaced = nearest.map(|at| workers.remove(at)).filter(|worker| worker.listed);
                listed = replaced.is_some();
            }
            while id.is_empty() || find(workers, &id).is_some() {
                id = format!("{}{}-{:04x}", spec.backend, spec.device, rand::random::<u16>());
            }
            workers.push(Worker {
                info: WorkerInfo {
                    id: id.clone(),
                    kind: WorkerKind::Llm,
                    backend: spec.backend,
                    device: spec.device,
                    model: spec.model.clone(),
                    state: WorkerState::Starting,
                    active: 0,
                    job_id: Some(job.id.clone()),
                    reason: None,
                },
                context: spec.context,
                listed,
                start: job.cancel.clone(),
                stop: stop.clone(),
                program: None,
                address: None,
            });
        });
        if let Some(Err(error)) = replaced.map(|worker| list.replace(&worker.spec(), spec.clone())) {
            tracing::error!("The next hive will not start worker '{id}' as it is now: {error:#}");
        }
        (id, listed, stop)
    }

    /// Find or install all that a worker needs.
    async fn prepare(&self, spec: &Spec, choice: Option<Choice>, job: &JobCtx) -> Result<Launch> {
        let Choice { device, own, .. } = match choice {
            Some(choice) => choice,
            None => {
                let look = self.look_for(spec.backend, spec.device, job).await;
                self.builds.choose(&look, Some(spec.backend), Some(spec.device)).await?
            }
        };
        let model = self.models.find(&spec.model)?;
        job.progress(format!("Starting a {} worker with '{}' on device {}", spec.backend, model.id, spec.device));

        let (device, env) = launch(&device, &self.builds.library_path);
        let program = self.builds.or_released(own, WorkerKind::Llm, spec.backend, job).await?;
        Ok(Launch { program, model: model.id, model_path: model.path, device, context: spec.context, env })
    }

    /// The devices for a worker of the last hive. The driver of a card can come up later than this hive, so it waits a
    /// while for the card. Without need of one it does not wait for nvidia-smi either.
    async fn look_for(&self, backend: Backend, index: u32, job: &JobCtx) -> Look {
        if backend != Backend::Cuda {
            return Look::without_cards();
        }
        let wait = async {
            let until = Instant::now() + self.limits.card * CARD_PAUSES;
            loop {
                let look = self.devices.look(self.limits.card).await;
                if look.has(backend, index) || Instant::now() >= until {
                    return look;
                }
                let failure = look.failure.map(|failure| format!(": {failure}")).unwrap_or_default();
                job.progress(format!("Waits for {backend} device {index}{failure}"));
                sleep(self.limits.card).await;
            }
        };
        job.cancel.run_until_cancelled(wait).await.unwrap_or_default()
    }

    /// Run a worker until it ends, and tell so in its record.
    async fn supervise(self, id: String, launch: Launch, stop: CancellationToken) {
        let mut tries = 1;
        let end = loop {
            match self.run(&id, &launch, &stop).await {
                Ok(End::PortTaken) if tries < PORT_TRIES => tries += 1,
                end => break end,
            }
        };
        let reason = match end {
            Ok(End::Stopped) => None,
            Ok(End::PortTaken) => Some(format!("Its port was taken, {PORT_TRIES} times")),
            Ok(End::Failed(reason)) => Some(reason),
            Err(error) => Some(format!("{error:#}")),
        };
        if let Some(reason) = &reason {
            tracing::error!("Worker '{id}' failed: {reason}");
        }
        self.end(&id, reason);
    }

    /// One process of a worker, from its start until it has ended
    async fn run(&self, id: &str, launch: &Launch, stop: &CancellationToken) -> Result<End> {
        // The worker listens on the port only later, so another program can take it first.
        let port = std::net::TcpListener::bind("127.0.0.1:0")?.local_addr()?.port();
        let token = new_secret();
        let path = self.logs.join(format!("{id}.log"));
        let log = File::create(&path).with_context(|| path.display().to_string())?;
        let mut child = Command::new(&launch.program)
            .arg("--model")
            .arg(&launch.model_path)
            .args(["--model-id", &launch.model, "--port", &port.to_string(), "--device", &launch.device.to_string()])
            .args(launch.context.iter().flat_map(|context| ["--context".into(), context.to_string()]))
            .arg("--stop-with-parent")
            .envs(launch.env.iter().map(|(name, value)| (name, value)))
            .env("RBEE_WORKER_TOKEN", &token)
            .envs(self.settings.log.iter().map(|filter| ("RUST_LOG", filter)))
            .stdin(Stdio::piped())
            .stdout(log.try_clone()?)
            .stderr(log)
            // Ctrl-C in the terminal of the hive must not reach it.
            .process_group(0)
            .kill_on_drop(true)
            .spawn()
            .with_context(|| format!("Could not start {}", launch.program.display()))?;
        // The system closes it when this hive is gone, and then the worker ends.
        let _stdin = child.stdin.take();
        let url = format!("http://127.0.0.1:{port}");
        self.change(id, |worker| worker.address = Some(Address { url: url.clone(), token }));

        let mut ready = false;
        let mut last_step = Instant::now();
        loop {
            let pause = if ready { self.limits.look_ready } else { self.limits.look_starting };
            let health = async {
                sleep(pause).await;
                self.health(&url).await
            };
            tokio::select! {
                biased;
                _ = stop.cancelled() => {
                    stop_process(&mut child, if ready { self.limits.stop } else { Duration::ZERO }).await?;
                    return Ok(End::Stopped);
                }
                status = child.wait() => {
                    let status = status?;
                    if status.code() == Some(EXIT_PORT_TAKEN) {
                        return Ok(End::PortTaken);
                    }
                    return Ok(End::Failed(format!("It ended with {status}. {}", end_of_log(&path))));
                }
                health = health => {
                    let idle = match &health {
                        Some(WorkerHealth::Loading { idle_ms } | WorkerHealth::Ready { busy: true, idle_ms, .. }) => {
                            Some(Duration::from_millis(*idle_ms))
                        }
                        Some(WorkerHealth::Ready { busy: false, .. }) => Some(Duration::ZERO),
                        None => None,
                    };
                    if let Some(idle) = idle {
                        last_step = Instant::now().checked_sub(idle).unwrap_or(last_step);
                    }
                    if last_step.elapsed() >= self.limits.stuck {
                        child.kill().await?;
                        let time = self.limits.stuck.as_secs();
                        return Ok(End::Failed(format!("It was stuck: no progress for {time} s. {}", end_of_log(&path))));
                    }
                    if !ready && matches!(&health, Some(WorkerHealth::Ready { model, .. }) if *model == launch.model) {
                        ready = true;
                        self.became_ready(id);
                    }
                }
            }
        }
    }

    async fn health(&self, url: &str) -> Option<WorkerHealth> {
        let request = self.http.get(format!("{url}/health")).timeout(Duration::from_secs(5));
        request.send().await.ok()?.json().await.ok()
    }

    fn became_ready(&self, id: &str) {
        let mut list = self.list();
        let mut added = None;
        self.change(id, |worker| {
            if worker.info.state != WorkerState::Starting {
                return;
            }
            worker.info.state = WorkerState::Ready;
            worker.info.job_id = None;
            if !std::mem::replace(&mut worker.listed, true) {
                added = Some(worker.spec());
            }
        });
        if let Some(Err(error)) = added.map(|spec| list.add(spec)) {
            tracing::error!("The next hive will not start worker '{id}': {error:#}");
        }
    }

    /// Tell a worker to end, for good. The inner result says whether that is saved.
    fn begin_stop(&self, id: &str) -> Result<Result<()>, JobError> {
        let mut list = self.list();
        let (mut found, mut removed) = (false, None);
        self.table.send_if_modified(|workers| {
            let Some(at) = workers.iter().position(|worker| worker.info.id == id) else { return false };
            found = true;
            let worker = &mut workers[at];
            if std::mem::take(&mut worker.listed) {
                removed = Some(worker.spec());
            }
            match worker.info.state {
                WorkerState::Failed => drop(workers.remove(at)),
                state => {
                    if state == WorkerState::Starting {
                        worker.start.cancel();
                    }
                    worker.info.state = WorkerState::Stopping;
                    worker.stop.cancel();
                }
            }
            true
        });
        if !found {
            return Err(unknown(id));
        }
        Ok(removed.map_or(Ok(()), |spec| list.remove(&spec)))
    }

    /// The process of a worker has ended, or never started. `reason` says why when nobody asked for that. Its record
    /// goes, unless it failed or the next hive starts it again.
    fn end(&self, id: &str, reason: Option<String>) {
        self.table.send_modify(|workers| {
            let Some(at) = workers.iter().position(|worker| worker.info.id == id) else { return };
            let worker = &mut workers[at];
            let stopped = reason.is_none() || worker.info.state == WorkerState::Stopping;
            if stopped && !worker.listed {
                workers.remove(at);
                return;
            }
            worker.info.state = WorkerState::Failed;
            worker.info.reason = Some(reason.unwrap_or_else(|| "Its start was cancelled".into()));
            worker.info.job_id = None;
            worker.address = None;
        });
    }
}

/// Follows the workers, their programs and the devices of a hive
pub(crate) struct Changes {
    table: watch::Receiver<Vec<Worker>>,
    devices: watch::Receiver<Look>,
    programs: watch::Receiver<()>,
}

impl Changes {
    /// The workers as they are now
    pub(crate) fn workers(&mut self) -> Vec<WorkerInfo> {
        self.table.borrow_and_update().iter().map(|worker| worker.info.clone()).collect()
    }

    /// The devices as the last look found them
    pub(crate) fn devices(&mut self) -> Vec<Device> {
        self.devices.borrow_and_update().devices.clone()
    }

    /// Wait for a change since the last look.
    pub(crate) async fn next(&mut self) {
        tokio::select! {
            Ok(()) = self.table.changed() => {}
            Ok(()) = self.devices.changed() => {}
            Ok(()) = self.programs.changed() => {}
            else => std::future::pending().await,
        }
    }
}

/// Counts as an answer of a worker while it lives
struct Active {
    workers: Workers,
    id: String,
}

impl Drop for Active {
    fn drop(&mut self) {
        self.workers.change(&self.id, |worker| worker.info.active -= 1);
    }
}

fn unknown(id: &str) -> JobError {
    JobError::new(ErrorCode::NotFound, format!("This machine has no worker '{id}'"))
}

/// The number of the device that the worker is told, and what goes into its environment
fn launch(device: &Device, library_path: &str) -> (u32, Vec<(&'static str, String)>) {
    let mut env = Vec::from_iter(worker_builds::libraries(device.backend, library_path));
    let index = match (device.backend, &device.uuid) {
        // nvidia-smi numbers the cards by slot and CUDA by speed, so the worker sees only its own.
        (Backend::Cuda, Some(uuid)) => {
            env.push(("CUDA_VISIBLE_DEVICES", uuid.clone()));
            0
        }
        _ => device.index,
    };
    (index, env)
}

/// End a process: ask it to, and after `patience` make it.
async fn stop_process(child: &mut Child, patience: Duration) -> Result<()> {
    if let Some(pid) = child.id().filter(|_| !patience.is_zero()) {
        // The child was not waited for, so the number is still its own.
        let _ = kill(Pid::from_raw(pid as i32), Signal::SIGTERM);
        if let Ok(ended) = timeout(patience, child.wait()).await {
            ended?;
            return Ok(());
        }
    }
    Ok(child.kill().await?)
}

fn end_of_log(path: &Path) -> String {
    let read = || {
        let mut log = File::open(path)?;
        let length = log.metadata()?.len();
        log.seek(SeekFrom::Start(length.saturating_sub(16 << 10)))?;
        let mut end = Vec::new();
        log.read_to_end(&mut end)?;
        std::io::Result::Ok(end)
    };
    let end = read().unwrap_or_default();
    let end = String::from_utf8_lossy(&end);
    let lines: Vec<&str> = end.trim().lines().collect();
    let last = &lines[lines.len().saturating_sub(LOG_LINES)..];
    if last.is_empty() {
        return "Its log is empty.".into();
    }
    format!("The end of its log:\n{}", last.join("\n"))
}

#[cfg(test)]
mod tests;

//! The rules for workers, with real processes: examples/fake_worker.rs of the worker. The words in a model file say how
//! it loads. The limits are short, so a second here is minutes for a user.

use super::*;
use crate::devices::tests::put;
use crate::job_router::{accept, HiveState};
use crate::state::snapshots;
use rbee_contract::{InferReport, JobEvent, ModelList, WorkerList};
use rbee_jobs::{Cancel, ClientError, RemoteJob};
use serde_json::json;
use std::collections::{BTreeMap, BTreeSet};

const SHORT: Limits = Limits {
    look_starting: Duration::from_millis(20),
    look_ready: Duration::from_millis(20),
    stuck: Duration::from_millis(1500),
    stop: Duration::from_millis(1500),
    still: Duration::from_secs(10),
    card: Duration::from_millis(500),
};

/// Two cards, numbered by slot
const NVIDIA_SMI: &str = "echo '0, GPU-aaaa, T4, 16384, 7.5'
echo '1, GPU-bbbb, NVIDIA GeForce RTX 3090, 24576, 8.6'";

fn fake_worker() -> PathBuf {
    let test = std::env::current_exe().unwrap();
    let mut paths = test.ancestors().map(|folder| folder.join("examples/fake_worker"));
    paths.find(|path| path.is_file()).expect("first: cargo build -p llm-worker-rbee --example fake_worker")
}

fn id_of_model(name: &str) -> String {
    format!("org/{name}:a.gguf")
}

fn cpu(name: &str) -> Spec {
    Spec { model: id_of_model(name), backend: Backend::Cpu, device: 0, context: None }
}

/// The fake worker in `folder`, as the program for `backend`
fn add_program(folder: &Path, backend: Backend) {
    std::fs::create_dir_all(folder).unwrap();
    // There already for the second hive in a folder
    let _ = std::os::unix::fs::symlink(fake_worker(), folder.join(WorkerKind::Llm.program(backend)));
}

struct Hive {
    state: HiveState,
    workers: Workers,
    /// Where its models are
    models: PathBuf,
    jobs: Jobs,
    client: JobClient,
}

impl Hive {
    /// A hive that keeps everything in `folder`, and whose workers do not fall asleep
    async fn new(folder: &Path) -> Self {
        Self::whose_workers_sleep(folder, None).await
    }

    async fn whose_workers_sleep(folder: &Path, after: Option<Duration>) -> Self {
        let program = folder.join("nvidia-smi");
        if !program.exists() {
            put(&program, NVIDIA_SMI);
        }
        let mut state = HiveState::in_folder(folder);
        for backend in [Backend::Cpu, Backend::Cuda] {
            add_program(&folder.join("beside"), backend);
        }
        state.workers.limits = SHORT;
        state.workers.sleep_after = after;
        let (workers, models, jobs) = (state.workers.clone(), folder.join("models"), Jobs::default());

        let (starter, all) = (jobs.clone(), state.clone());
        let routes = rbee_jobs::routes(jobs.clone(), move |operation| accept(&starter, &all, operation));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let client = JobClient {
            http: JobClient::http(),
            base_url: format!("http://{}", listener.local_addr().unwrap()),
            token: None,
            name: "hive".into(),
            update: "update".into(),
        };
        let router = routes.layer(rbee_jobs::protocol_layer());
        tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Self { state, workers, models, jobs, client }
    }

    async fn start(&self, operation: Value) -> RemoteJob {
        self.client.start(&operation).await.unwrap()
    }

    /// Start a worker for the model org/`name`, whose file has the text `load`.
    async fn load(&self, name: &str, load: &str) -> RemoteJob {
        crate::models::tests::add_model(&self.models, &id_of_model(name), load);
        self.start(json!({"operation": "worker_spawn", "model": format!("org/{name}"), "worker": "cpu"})).await
    }

    /// The id of a worker that is ready
    async fn ready(&self, name: &str, load: &str) -> String {
        id_of(self.load(name, load).await).await
    }

    async fn stop(&self, id: &str) -> Result<(), ClientError> {
        self.start(json!({"operation": "worker_stop", "worker_id": id})).await.finish(|_| ()).await
    }

    async fn ask(&self, id: &str, prompt: &str) -> RemoteJob {
        let model = self.infos().into_iter().find(|worker| worker.id == id).unwrap().model;
        let request = json!({"model": model, "prompt": prompt});
        self.start(json!({"operation": "infer", "worker_id": id, "request": request})).await
    }

    /// The whole answer
    async fn answer(&self, id: &str, prompt: &str) -> String {
        let mut text = String::new();
        let read = |event| {
            if let JobEvent::Token { text: token } = event {
                text.push_str(&token);
            }
        };
        self.ask(id, prompt).await.finish::<InferReport>(read).await.unwrap();
        text
    }

    fn infos(&self) -> Vec<WorkerInfo> {
        self.workers.changes().workers()
    }

    fn listed(&self) -> Vec<Spec> {
        let text = std::fs::read_to_string(&self.workers.list().path).unwrap_or_else(|_| "[]".into());
        serde_json::from_str(&text).unwrap()
    }

    /// Wait until the only worker is in this state.
    async fn until(&self, state: WorkerState) -> WorkerInfo {
        let mut workers = self.until_workers(|workers| matches!(workers, [worker] if worker.state == state)).await;
        workers.remove(0)
    }

    async fn until_workers(&self, met: impl Fn(&[WorkerInfo]) -> bool) -> Vec<WorkerInfo> {
        let mut changes = self.workers.changes();
        let found = async {
            loop {
                let workers = changes.workers();
                if met(&workers) {
                    return workers;
                }
                changes.next().await;
            }
        };
        timeout(Duration::from_secs(20), found).await.unwrap_or_else(|_| panic!("not so: {:?}", self.infos()))
    }

    /// Wait until the worker is asleep and its process has ended.
    async fn until_asleep(&self, id: &str) {
        let mut table = self.workers.table.subscribe();
        let asleep = |worker: &Worker| worker.info.asleep && worker.info.active == 0 && worker.address.is_none();
        let asleep = table.wait_for(|workers| find(workers, id).is_some_and(asleep));
        assert!(timeout(Duration::from_secs(20), asleep).await.is_ok(), "{:?}", self.infos());
    }
}

async fn id_of(job: RemoteJob) -> String {
    timeout(Duration::from_secs(20), job.finish::<WorkerSpawned>(|_| ())).await.unwrap().unwrap().worker_id
}

async fn failure(job: RemoteJob) -> JobError {
    match timeout(Duration::from_secs(20), job.finish::<Value>(|_| ())).await.unwrap() {
        Err(ClientError::Failed(error)) => error,
        other => panic!("{other:?}"),
    }
}

/// Process ids of the workers whose model is in `folder`
async fn processes(folder: &Path) -> Vec<i32> {
    let path = format!("{}.*--stop-with-parent", folder.display());
    let output = Command::new("pgrep").args(["-f", &path]).output().await.unwrap();
    String::from_utf8(output.stdout).unwrap().lines().map(|line| line.parse().unwrap()).collect()
}

async fn until_a_process(folder: &Path) {
    while processes(folder).await.is_empty() {
        sleep(Duration::from_millis(20)).await;
    }
}

/// Or it is killed, and what it had to write at its end is lost
#[test]
fn the_hive_has_stopped_its_workers_before_it_must_end() {
    assert!(LAST_ANSWER < LIMITS.stop);
    let jobs = rbee_contract::CANCEL_WAIT.max(LIMITS.stop + KILL_TIME);
    assert!(jobs + rbee_jobs::DRAIN < rbee_daemon::HIVE.stop_limit);
}

#[tokio::test]
async fn a_worker_is_starting_and_then_ready_and_ends_with_a_stop() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    let job = hive.load("a", "reading 500").await;

    let worker = hive.until(WorkerState::Starting).await;
    assert!(worker.id.starts_with("cpu0-") && worker.id.len() == "cpu0-7f3a".len(), "{}", worker.id);
    assert!(worker.job_id.as_deref().is_some_and(|job| job.starts_with("job-")));
    let error = failure(hive.ask(&worker.id, "Hello").await).await;
    assert_eq!((error.code, error.message), (ErrorCode::Unavailable, format!("Worker '{}' is still starting", worker.id)));
    assert_eq!(hive.listed(), []);

    let id = id_of(job).await;
    let ready = WorkerInfo { state: WorkerState::Ready, job_id: None, ..worker };
    assert_eq!(hive.infos(), std::slice::from_ref(&ready));
    assert_eq!(hive.listed(), [cpu("a")]);
    assert_eq!(hive.answer(&id, "Hello").await, "You said: Hello");

    let mut answer = hive.ask(&id, "for ever").await;
    answer.next().await.unwrap();
    assert_eq!(hive.infos()[0].active, 1);
    answer.cancel().await.unwrap();
    assert_eq!(hive.infos()[0].active, 0);

    hive.stop(&id).await.unwrap();
    assert_eq!((hive.infos(), hive.listed(), processes(folder.path()).await), (vec![], vec![], vec![]));
}

#[tokio::test]
async fn a_worker_that_ends_at_once_failed_with_the_end_of_its_log() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    let since = Instant::now();
    let error = failure(hive.load("a", "broken").await).await;
    assert!(since.elapsed() < Duration::from_secs(2), "{:?}", since.elapsed());
    assert!(error.message.contains("exit status: 1") && error.message.contains("The model is broken"), "{error}");
    let failed = hive.until(WorkerState::Failed).await;
    assert!(error.message.ends_with(failed.reason.as_deref().unwrap()));
    assert_eq!((failed.job_id, hive.listed()), (None, vec![]));
    assert_eq!(failure(hive.ask(&failed.id, "Hello").await).await.code, ErrorCode::Unavailable);

    // The same again takes its place, another does not.
    let other = hive.ready("b", "").await;
    let ids = |hive: &Hive| hive.infos().into_iter().map(|worker| worker.id).collect::<Vec<_>>();
    assert_eq!(ids(&hive), [failed.id, other.clone()]);
    let again = hive.ready("a", "").await;
    assert_eq!(ids(&hive), [other.clone(), again.clone()]);

    // A stop takes one that failed off the list.
    signal(processes(folder.path()).await, Signal::SIGKILL);
    let mut changes = hive.workers.changes();
    while !changes.workers().iter().all(|worker| worker.state == WorkerState::Failed) {
        timeout(Duration::from_secs(5), changes.next()).await.unwrap();
    }
    assert!(hive.infos()[0].reason.as_deref().unwrap().contains("signal: 9"));
    hive.stop(&other).await.unwrap();
    assert_eq!((ids(&hive), hive.listed()), (vec![again], vec![cpu("a")]));
}

fn signal(pids: Vec<i32>, signal: Signal) {
    for pid in pids {
        kill(Pid::from_raw(pid), signal).unwrap();
    }
}

#[tokio::test]
async fn only_a_worker_that_gets_no_step_further_is_stuck() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    // Longer than the limit, but it goes on reading
    let id = hive.ready("slow", "reading 3000").await;

    let mut answer = hive.ask(&id, "for ever").await;
    let since = Instant::now();
    while since.elapsed() < SHORT.stuck * 2 {
        assert!(answer.next().await.unwrap().is_some());
    }
    answer.cancel().await.unwrap();
    sleep(SHORT.stuck * 2).await;
    assert_eq!(hive.infos()[0].state, WorkerState::Ready);

    // Its engine stands still, while it goes on to answer over HTTP.
    let error = failure(hive.ask(&id, "block").await).await;
    assert_eq!(error.code, ErrorCode::Unavailable);
    let failed = hive.until(WorkerState::Failed).await;
    assert!(failed.reason.as_deref().unwrap().contains("stuck"), "{failed:?}");
    assert_eq!((processes(folder.path()).await, failed.active), (vec![], 0));

    hive.stop(&id).await.unwrap();
    let error = failure(hive.load("endless", "endless").await).await;
    assert!(error.message.contains("stuck"), "{error}");
    assert!(processes(folder.path()).await.is_empty());
}

/// It answers nothing at all.
#[tokio::test]
async fn a_worker_that_is_frozen_is_stuck() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    hive.ready("a", "").await;
    signal(processes(folder.path()).await, Signal::SIGSTOP);
    // The question that is under way has its own limit of 5 s.
    let failed = hive.until(WorkerState::Failed).await;
    assert!(failed.reason.unwrap().contains("stuck"));
    assert!(processes(folder.path()).await.is_empty());
}

#[tokio::test]
async fn a_cancelled_start_leaves_no_process() {
    for load in ["endless", "deaf endless"] {
        let folder = tempfile::tempdir().unwrap();
        let hive = Hive::new(folder.path()).await;
        // By a cancel of the job, and by a stop of the worker
        for stop in [false, true] {
            let mut job = hive.load(if stop { "a" } else { "b" }, load).await;
            until_a_process(folder.path()).await;
            sleep(Duration::from_millis(300)).await;
            let since = Instant::now();
            if stop {
                hive.stop(&hive.infos()[0].id).await.unwrap();
            } else {
                assert!(matches!(job.cancel().await, Ok(Cancel::Ended(JobEvent::Cancelled))));
            }
            assert!(since.elapsed() < SHORT.stop, "{:?}", since.elapsed());
            assert_eq!((hive.infos(), hive.listed(), processes(folder.path()).await), (vec![], vec![], vec![]));
            assert!(job.finish::<Value>(|_| ()).await.is_err());
        }
    }
}

#[tokio::test]
async fn a_stop_ends_a_worker_that_does_not_listen_and_no_other() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    let (first, second) = tokio::join!(hive.load("a", "deaf"), hive.load("b", ""));
    let (first, second) = tokio::join!(id_of(first), id_of(second));
    let urls: BTreeSet<String> =
        hive.workers.table.borrow().iter().map(|worker| worker.address.clone().unwrap().url).collect();
    assert_eq!((urls.len(), processes(folder.path()).await.len()), (2, 2));

    let since = Instant::now();
    hive.stop(&first).await.unwrap();
    assert!(since.elapsed() >= SHORT.stop);
    assert_eq!(processes(folder.path()).await.len(), 1);
    assert_eq!((hive.infos().len(), hive.listed()), (1, vec![cpu("b")]));
    assert_eq!(hive.answer(&second, "Hello").await, "You said: Hello");
}

#[tokio::test]
async fn an_answer_whose_worker_dies_fails_once() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    let id = hive.ready("a", "").await;
    let mut events = Vec::new();
    let outcome = hive.ask(&id, "die").await.finish::<Value>(|event| events.push(event)).await;
    let Err(ClientError::Failed(error)) = outcome else { panic!("{outcome:?}") };
    assert_eq!(error.code, ErrorCode::Unavailable);
    assert_eq!(events, [JobEvent::Token { text: "You".into() }]);
    assert!(hive.until(WorkerState::Failed).await.reason.unwrap().contains("signal"));
    // It crashed, but the user still wants it.
    assert_eq!(hive.listed(), [cpu("a")]);
}

#[tokio::test]
async fn the_next_hive_starts_what_the_user_did_not_stop() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    let (a, _b, _c) = (hive.ready("a", "").await, hive.ready("b", "deaf").await, hive.ready("c", "deaf").await);
    hive.stop(&a).await.unwrap();
    let mut answer = hive.ask(&hive.infos()[0].id, "for a second").await;
    answer.next().await.unwrap();

    // Both do not listen; one after the other would take twice as long.
    let since = Instant::now();
    tokio::join!(hive.jobs.shutdown(), hive.workers.clone().shutdown());
    assert!(since.elapsed() < SHORT.stop * 2, "{:?}", since.elapsed());
    assert!(processes(folder.path()).await.is_empty());
    assert_eq!(answer.finish::<InferReport>(|_| ()).await.unwrap().completion_tokens, 10);
    assert_eq!(hive.listed(), [cpu("b"), cpu("c")]);

    std::fs::write(folder.path().join("models/c/model.gguf"), "broken").unwrap();
    for _ in 0..2 {
        let hive = Hive::new(folder.path()).await;
        hive.workers.restore(&hive.jobs);
        let mut changes = hive.workers.changes();
        let states = loop {
            let workers = changes.workers();
            if workers.len() == 2 && workers.iter().all(|worker| worker.state != WorkerState::Starting) {
                break workers.into_iter().map(|worker| (worker.model, worker.state)).collect::<BTreeMap<_, _>>();
            }
            timeout(Duration::from_secs(20), changes.next()).await.unwrap();
        };
        assert_eq!(states[&id_of_model("b")], WorkerState::Ready);
        assert_eq!(states[&id_of_model("c")], WorkerState::Failed);
        assert_eq!(hive.listed(), [cpu("b"), cpu("c")]);
        tokio::join!(hive.jobs.shutdown(), hive.workers.clone().shutdown());
    }
}

#[tokio::test]
async fn a_worker_gets_the_context_that_was_asked_for_also_from_the_next_hive() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    let usual = hive.ready("a", "").await;
    assert_eq!(hive.answer(&usual, "context").await, "You said: 8192");
    hive.stop(&usual).await.unwrap();

    let spawn = json!({"operation": "worker_spawn", "model": "org/a", "worker": "cpu", "context": 2048});
    let small = id_of(hive.start(spawn).await).await;
    assert_eq!(hive.answer(&small, "context").await, "You said: 2048");
    let listed = [Spec { context: Some(2048), ..cpu("a") }];
    assert_eq!(hive.listed(), listed);
    tokio::join!(hive.jobs.shutdown(), hive.workers.clone().shutdown());

    let hive = Hive::new(folder.path()).await;
    hive.workers.restore(&hive.jobs);
    let restored = hive.until(WorkerState::Ready).await.id;
    assert_eq!(hive.answer(&restored, "context").await, "You said: 2048");
    assert_eq!(hive.listed(), listed);
    hive.stop(&restored).await.unwrap();
    assert_eq!(hive.listed(), []);
}

#[tokio::test]
async fn a_worker_with_another_context_takes_the_place_of_one_that_failed() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    hive.ready("a", "").await;
    signal(processes(folder.path()).await, Signal::SIGKILL);
    hive.until(WorkerState::Failed).await;
    assert_eq!(hive.listed(), [cpu("a")]);

    let spawn = json!({"operation": "worker_spawn", "model": "org/a", "worker": "cpu", "context": 2048});
    let small = id_of(hive.start(spawn).await).await;
    let ids: Vec<_> = hive.infos().into_iter().map(|info| info.id).collect();
    assert_eq!(ids, [small]);
    assert_eq!(hive.listed(), [Spec { context: Some(2048), ..cpu("a") }]);
    tokio::join!(hive.jobs.shutdown(), hive.workers.clone().shutdown());

    let hive = Hive::new(folder.path()).await;
    hive.workers.restore(&hive.jobs);
    let restored = hive.until(WorkerState::Ready).await.id;
    assert_eq!(hive.infos().len(), 1);
    assert_eq!(hive.answer(&restored, "context").await, "You said: 2048");
    hive.stop(&restored).await.unwrap();
    assert_eq!(hive.listed(), []);
}

/// The list can hold a model twice on one device, and one of them can fail before the other gets its record.
#[tokio::test]
async fn workers_of_the_list_do_not_take_the_place_of_each_other() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    let mut changes = hive.workers.changes();
    // They fail, because the model is not here.
    for (count, context) in [(1, None), (2, Some(2048))] {
        let (workers, spec) = (hive.workers.clone(), Spec { context, ..cpu("a") });
        assert!(hive.jobs.start(Policy::ToEnd, |job| async move { workers.start(spec, None, &job).await }).is_ok());
        let failed = async {
            while changes.workers().iter().filter(|worker| worker.state == WorkerState::Failed).count() < count {
                changes.next().await;
            }
        };
        timeout(Duration::from_secs(20), failed).await.unwrap_or_else(|_| panic!("{:?}", hive.infos()));
    }
}

#[tokio::test]
async fn a_cancel_keeps_a_worker_of_the_last_hive_in_the_list() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    hive.ready("a", "").await;
    tokio::join!(hive.jobs.shutdown(), hive.workers.clone().shutdown());

    std::fs::write(folder.path().join("models/a/model.gguf"), "endless").unwrap();
    let hive = Hive::new(folder.path()).await;
    hive.workers.restore(&hive.jobs);
    let job = hive.until(WorkerState::Starting).await.job_id.unwrap();
    until_a_process(folder.path()).await;
    assert_eq!(hive.jobs.cancel(&job).await, Some(Cancel::Ended(JobEvent::Cancelled)));
    let failed = hive.until(WorkerState::Failed).await;
    assert_eq!((failed.reason.as_deref(), hive.listed()), (Some("Its start was cancelled"), vec![cpu("a")]));
    assert!(processes(folder.path()).await.is_empty());
    hive.stop(&failed.id).await.unwrap();
    assert_eq!((hive.infos(), hive.listed()), (vec![], vec![]));
}

#[tokio::test]
async fn a_cuda_worker_sees_only_its_own_card() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    let cpu = hive.ready("a", "").await;
    let spawn = json!({"operation": "worker_spawn", "model": "org/a", "worker": "cuda", "device": 1});
    let cuda = id_of(hive.start(spawn).await).await;
    assert!(cuda.starts_with("cuda1-"), "{cuda}");
    let place = hive.answer(&cuda, "where").await;
    // /made/up comes from the settings of the hive.
    assert!(place.starts_with("You said: 0 GPU-bbbb /made/up"), "{place}");
    assert!(!hive.answer(&cpu, "where").await.contains("GPU-"));

    let missing = json!({"operation": "worker_spawn", "model": "org/a", "worker": "cuda", "device": 2});
    assert_eq!(failure(hive.start(missing).await).await.code, ErrorCode::InvalidRequest);
}

#[tokio::test]
async fn a_taken_port_is_tried_again_and_not_for_ever() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    let program = folder.path().join("beside/llm-worker-rbee-cpu");
    let count = folder.path().join("count");
    let use_program = |taken: u32| {
        let _ = std::fs::remove_file(&count);
        let script = format!(
            "[ $1 = --version ] && exec '{fake}' $1\necho x >> '{count}'\n[ $(wc -l < '{count}') -gt {taken} ] || exit {EXIT_PORT_TAKEN}\nexec '{fake}' \"$@\"\n",
            count = count.display(),
            fake = fake_worker().display(),
        );
        put(&program, &script);
    };
    use_program(PORT_TRIES - 1);
    hive.ready("a", "").await;
    use_program(PORT_TRIES);
    let error = failure(hive.load("b", "").await).await;
    assert!(error.message.contains("Its port was taken"), "{error}");
}

const NO_DRIVER: &str = "echo 'NVIDIA-SMI has failed'; exit 9";

/// A hive after one in the same folder that started a worker on the second card
async fn hive_after_a_cuda_worker(folder: &Path) -> Hive {
    let hive = Hive::new(folder).await;
    crate::models::tests::add_model(&hive.models, &id_of_model("a"), "");
    let spawn = json!({"operation": "worker_spawn", "model": "org/a", "worker": "cuda", "device": 1});
    id_of(hive.start(spawn).await).await;
    tokio::join!(hive.jobs.shutdown(), hive.workers.clone().shutdown());
    Hive::new(folder).await
}

#[tokio::test]
async fn a_worker_of_the_last_hive_waits_for_a_card_that_comes_up_late() {
    let folder = tempfile::tempdir().unwrap();
    let hive = hive_after_a_cuda_worker(folder.path()).await;
    // First no driver, then only one card of the two
    put(&folder.path().join("nvidia-smi"), NO_DRIVER);
    hive.workers.restore(&hive.jobs);
    let until = async |met: &dyn Fn(&Look) -> bool| {
        let mut last = hive.workers.devices.last();
        timeout(Duration::from_secs(20), last.wait_for(|look| met(look))).await.unwrap().unwrap();
    };
    until(&|look| look.failure.is_some()).await;
    assert_eq!(hive.infos()[0].state, WorkerState::Starting);
    put(&folder.path().join("nvidia-smi"), "echo '0, GPU-aaaa, T4, 16384, 7.5'");
    until(&|look| look.devices.len() == 2).await;
    assert_eq!(hive.infos()[0].state, WorkerState::Starting);
    put(&folder.path().join("nvidia-smi"), NVIDIA_SMI);
    let ready = hive.until(WorkerState::Ready).await;
    assert_eq!((ready.backend, ready.device, hive.workers.devices().await.len()), (Backend::Cuda, 1, 3));
}

/// As without persistence mode, where each run of nvidia-smi takes longer than a request waits for it
#[tokio::test]
async fn a_worker_of_the_last_hive_waits_for_an_nvidia_smi_that_is_always_slow() {
    let folder = tempfile::tempdir().unwrap();
    let mut hive = hive_after_a_cuda_worker(folder.path()).await;
    put(&folder.path().join("nvidia-smi"), &format!("sleep 0.6\n{NVIDIA_SMI}"));
    let mut devices = Devices::new(folder.path().display().to_string());
    devices.answer_limit = Duration::from_millis(100);
    hive.workers.devices = Arc::new(devices);
    hive.workers.restore(&hive.jobs);
    let ready = hive.until(WorkerState::Ready).await;
    assert_eq!((ready.backend, ready.device), (Backend::Cuda, 1));
}

#[tokio::test]
async fn a_stop_does_not_wait_for_nvidia_smi() {
    let folder = tempfile::tempdir().unwrap();
    let hive = hive_after_a_cuda_worker(folder.path()).await;
    let asked = folder.path().join("asked");
    put(&folder.path().join("nvidia-smi"), &format!("touch '{}'; exec sleep 60", asked.display()));
    hive.workers.restore(&hive.jobs);
    let stopped = async {
        while !asked.exists() {
            sleep(Duration::from_millis(20)).await;
        }
        tokio::join!(hive.jobs.shutdown(), hive.workers.clone().shutdown());
    };
    timeout(Duration::from_secs(4), stopped).await.unwrap();
    assert_eq!(hive.listed().len(), 1);
}

#[tokio::test]
async fn a_card_that_does_not_come_up_is_not_waited_for_for_ever() {
    let folder = tempfile::tempdir().unwrap();
    let mut hive = hive_after_a_cuda_worker(folder.path()).await;
    hive.workers.limits.card = Duration::from_millis(5);
    let missing = "This machine has no cuda device 1: nvidia-smi failed: NVIDIA-SMI has failed";
    put(&folder.path().join("nvidia-smi"), NO_DRIVER);
    hive.workers.restore(&hive.jobs);
    assert_eq!(hive.until(WorkerState::Failed).await.reason.as_deref(), Some(missing));
    assert_eq!(hive.listed().len(), 1);

    // A user who asks for the card is told at once, and one who asks for none is told why it is the CPU.
    let spawn = json!({"operation": "worker_spawn", "model": "org/a", "worker": "cuda", "device": 1});
    assert_eq!(failure(hive.start(spawn).await).await.message, missing);
    let mut told = Vec::new();
    let job = hive.start(json!({"operation": "worker_spawn", "model": "org/a"})).await;
    job.finish::<WorkerSpawned>(|event| told.push(event)).await.unwrap();
    let JobEvent::Progress { message, .. } = &told[0] else { panic!("{told:?}") };
    assert_eq!(message, "nvidia-smi failed: NVIDIA-SMI has failed");
}

#[tokio::test]
async fn a_cpu_worker_of_the_last_hive_does_not_wait_for_nvidia_smi() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    hive.ready("a", "").await;
    tokio::join!(hive.jobs.shutdown(), hive.workers.clone().shutdown());
    let hive = Hive::new(folder.path()).await;
    let asked = folder.path().join("asked");
    put(&folder.path().join("nvidia-smi"), &format!("touch '{}'; exec sleep 60", asked.display()));
    hive.workers.restore(&hive.jobs);
    hive.until(WorkerState::Ready).await;
    assert!(!asked.exists());
}

#[tokio::test]
async fn a_start_asks_the_program_beside_the_hive_once() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    let (program, count) = (folder.path().join("beside/llm-worker-rbee-cpu"), folder.path().join("count"));
    let script = format!(
        "[ $1 = --version ] && echo x >> '{}'\nexec '{}' \"$@\"",
        count.display(),
        fake_worker().display()
    );
    put(&program, &script);
    hive.ready("a", "").await;
    assert_eq!(std::fs::read_to_string(&count).unwrap(), "x\n");
}

/// A hive that has only a card that the released worker does not run on, and no program beside it
async fn hive_with_an_old_card(folder: &Path) -> Hive {
    let hive = Hive::new(folder).await;
    put(&folder.join("nvidia-smi"), "echo '0, GPU-aaaa, T4, 16384, 7.5'");
    std::fs::remove_dir_all(folder.join("beside")).unwrap();
    hive
}

#[tokio::test]
async fn a_program_that_a_worker_uses_is_not_removed() {
    let folder = tempfile::tempdir().unwrap();
    let hive = hive_with_an_old_card(folder.path()).await;
    let programs = folder.path().join("workers").join(crate::VERSION);
    add_program(&programs, Backend::Cpu);
    let remove = json!({"operation": "worker_remove", "backend": "cpu"});

    let job = hive.load("a", "reading 500").await;
    hive.until(WorkerState::Starting).await;
    assert_eq!(failure(hive.start(remove.clone()).await).await.code, ErrorCode::Conflict);
    let id = id_of(job).await;
    let error = failure(hive.start(remove.clone()).await).await;
    assert_eq!(error.code, ErrorCode::Conflict);
    assert!(error.message.contains(&id), "{error}");
    assert!(programs.join("llm-worker-rbee-cpu").exists());

    hive.stop(&id).await.unwrap();
    hive.start(remove.clone()).await.finish::<Value>(|_| ()).await.unwrap();
    assert!(!programs.join("llm-worker-rbee-cpu").exists());
    assert_eq!(failure(hive.start(remove).await).await.code, ErrorCode::NotFound);

    // One that runs another file does not hold it.
    add_program(&folder.path().join("beside"), Backend::Cpu);
    add_program(&programs, Backend::Cpu);
    hive.ready("a", "").await;
    hive.workers.uninstall(Backend::Cpu).unwrap();
}

#[tokio::test]
async fn a_model_that_a_worker_uses_is_not_deleted() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    let delete = json!({"operation": "model_delete", "id": "org/a"});
    let job = hive.load("a", "reading 500").await;
    let id = hive.until(WorkerState::Starting).await.id;
    let refused = failure(hive.start(delete.clone()).await).await;
    assert!(refused.code == ErrorCode::Conflict && refused.message.contains(&id), "{refused}");
    id_of(job).await;
    assert_eq!(failure(hive.start(delete.clone()).await).await.code, ErrorCode::Conflict);
    let list = hive.start(json!({"operation": "model_list"})).await.finish::<ModelList>(|_| ()).await.unwrap();
    assert_eq!(list.models[0].used_by, std::slice::from_ref(&id));
    assert_eq!(hive.answer(&id, "Hello").await, "You said: Hello");

    hive.stop(&id).await.unwrap();
    hive.start(delete).await.finish::<Value>(|_| ()).await.unwrap();
    assert!(!hive.models.join("a").exists());
}

#[tokio::test]
async fn a_card_that_no_worker_runs_on_is_named_and_not_used() {
    let folder = tempfile::tempdir().unwrap();
    let hive = hive_with_an_old_card(folder.path()).await;
    add_program(&folder.path().join("beside"), Backend::Cpu);
    let reason = "T4: its compute capability is 7.5, the released cuda worker needs 8.0";
    hive.ready("a", "").await;

    let mut told = Vec::new();
    let job = hive.start(json!({"operation": "worker_spawn", "model": "org/a"})).await;
    let spawned = job.finish::<WorkerSpawned>(|event| told.push(event)).await.unwrap();
    assert!(spawned.worker_id.starts_with("cpu0-"), "{spawned:?}");
    assert!(matches!(&told[0], JobEvent::Progress { message, .. } if message == reason), "{told:?}");

    let mut next = snapshots(hive.state.clone(), CancellationToken::new()).await;
    let snapshot = next().await.unwrap();
    let obstacles: Vec<_> = snapshot.devices.iter().map(|device| device.obstacle.as_deref()).collect();
    assert_eq!(obstacles, [reason.strip_prefix("T4: "), None]);

    // Without a question to the release, which would be 'unavailable' here
    let error = failure(hive.start(json!({"operation": "worker_spawn", "model": "org/a", "worker": "cuda"})).await).await;
    assert_eq!((error.code, error.message.as_str()), (ErrorCode::InvalidRequest, reason));
}

#[tokio::test]
async fn an_upgrade_without_a_reachable_release_loses_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    hive.ready("a", "").await;
    tokio::join!(hive.jobs.shutdown(), hive.workers.clone().shutdown());

    let hive = hive_with_an_old_card(folder.path()).await;
    let old = folder.path().join("workers/0.0.1");
    add_program(&old, Backend::Cpu);
    hive.workers.restore(&hive.jobs);
    let failed = hive.until(WorkerState::Failed).await;
    assert!(failed.reason.as_deref().unwrap().starts_with("Could not install the cpu worker: "), "{failed:?}");
    assert!(old.join("llm-worker-rbee-cpu").exists());
    assert_eq!(hive.listed(), [cpu("a")]);
}

#[tokio::test]
async fn the_state_stream_tells_of_a_card_that_comes_up_late() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    let (driver, away) = (folder.path().join("nvidia-smi"), folder.path().join("away"));
    std::fs::rename(&driver, &away).unwrap();
    let mut next = snapshots(hive.state.clone(), CancellationToken::new()).await;
    assert_eq!(next().await.unwrap().devices.len(), 1);

    std::fs::rename(&away, &driver).unwrap();
    hive.workers.devices().await;
    assert_eq!(next().await.unwrap().devices.len(), 3);
    let _job = hive.load("a", "").await;
    let snapshot = next().await.unwrap();
    assert_eq!((snapshot.devices.len(), snapshot.workers.len()), (3, 1));
}

#[tokio::test]
async fn the_state_stream_tells_each_change() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    let stopping = CancellationToken::new();
    let mut next = snapshots(hive.state.clone(), stopping.clone()).await;

    let mut states = Vec::new();
    let mut work = None;
    loop {
        let snapshot = next().await.unwrap();
        assert_eq!(snapshot.devices.len(), 3);
        match (&snapshot.workers[..], &work) {
            ([], None) => work = Some(hive.load("a", "").await),
            ([], Some(_)) => break,
            ([worker], _) => {
                states.push(worker.state);
                assert_eq!(snapshot.models[0].used_by, std::slice::from_ref(&worker.id));
                if worker.state == WorkerState::Ready {
                    work = Some(hive.start(json!({"operation": "worker_stop", "worker_id": worker.id})).await);
                }
            }
            _ => panic!("{snapshot:?}"),
        }
    }
    assert_eq!(states, [WorkerState::Starting, WorkerState::Ready, WorkerState::Stopping]);
    let list = hive.start(json!({"operation": "worker_list"})).await.finish::<WorkerList>(|_| ()).await.unwrap();
    assert_eq!(list.workers, []);

    // Its readers do not hold up the end of the hive.
    stopping.cancel();
    assert!(timeout(Duration::from_secs(5), next()).await.unwrap().is_none());
}

#[tokio::test]
async fn the_state_stream_tells_of_worker_programs() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    let program = folder.path().join("workers").join(crate::VERSION);
    add_program(&program, Backend::Cpu);
    let mut next = snapshots(hive.state.clone(), CancellationToken::new()).await;
    assert_eq!(next().await.unwrap().installed[0].backend, Backend::Cpu);
    hive.start(json!({"operation": "worker_remove", "backend": "cpu"})).await.finish::<Value>(|_| ()).await.unwrap();
    assert_eq!(next().await.unwrap().installed, []);
}

#[tokio::test]
async fn a_list_that_can_not_be_read_is_not_written_over() {
    let folder = tempfile::tempdir().unwrap();
    let HiveState { models, .. } = HiveState::in_folder(folder.path());
    let path = folder.path().join("state/running-workers.json");
    std::fs::write(&path, "[{").unwrap();
    let settings = WorkerSettings { path: String::new(), log: None, sleep_after: None };
    let builds = HiveState::builds_in_folder(folder.path());
    let error = Workers::new(&folder.path().join("state"), models, builds, settings).err().expect("it starts");
    assert!(format!("{error:#}").contains("running-workers.json. Repair or delete it"), "{error:#}");
    assert_eq!(std::fs::read_to_string(path).unwrap(), "[{");
}

/// Time in which a worker falls asleep in these tests, and one in which it does not
const SOON: Option<Duration> = Some(Duration::from_secs(2));
const LATE: Option<Duration> = Some(Duration::from_secs(600));

#[test]
fn the_time_until_sleep_is_in_minutes_or_never_comes() {
    assert_eq!(SleepAfter::default(), SleepAfter(Some(Duration::from_secs(300))));
    assert_eq!("30".parse(), Ok(SleepAfter(Some(Duration::from_secs(1800)))));
    assert_eq!("never".parse(), Ok(SleepAfter(None)));
    for wrong in ["0", "-1", "5m", "1.5", "off"] {
        assert!(wrong.parse::<SleepAfter>().is_err(), "{wrong}");
    }
}

#[tokio::test]
async fn an_idle_worker_gives_its_memory_back_until_it_is_asked_something() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::whose_workers_sleep(folder.path(), SOON).await;
    let id = hive.ready("a", "reading 200").await;
    let ready = hive.infos();
    assert!(!ready[0].asleep);

    // Not while it answers, and that takes longer
    assert!(hive.answer(&id, "for three seconds").await.starts_with("You said: for three seconds"));
    assert_eq!(hive.infos(), ready);

    for _ in 0..2 {
        hive.until_asleep(&id).await;
        assert!(processes(folder.path()).await.is_empty());
        assert_eq!(hive.infos(), [WorkerInfo { asleep: true, ..ready[0].clone() }]);
        assert_eq!(hive.listed(), [cpu("a")]);

        // Requests that come together wake it once.
        let answers = tokio::join!(hive.answer(&id, "Hello"), hive.answer(&id, "Bye"));
        assert_eq!(answers, ("You said: Hello".into(), "You said: Bye".into()));
        assert_eq!(processes(folder.path()).await.len(), 1);
        assert_eq!(hive.infos(), ready);
    }

    // It is still there for all that uses its model and program, and a stop takes it off the list.
    hive.until_asleep(&id).await;
    let delete = json!({"operation": "model_delete", "id": "org/a"});
    assert_eq!(failure(hive.start(delete).await).await.code, ErrorCode::Conflict);
    timeout(Duration::from_secs(1), hive.stop(&id)).await.unwrap().unwrap();
    assert_eq!((hive.infos(), hive.listed()), (vec![], vec![]));
}

#[tokio::test]
async fn a_worker_that_may_not_sleep_stays_awake() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    hive.ready("a", "").await;
    sleep(SOON.unwrap() * 2).await;
    assert!(!hive.infos()[0].asleep);
    assert_eq!(processes(folder.path()).await.len(), 1);
}

#[tokio::test]
async fn a_worker_of_the_last_hive_uses_no_memory_until_it_is_asked_something() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::whose_workers_sleep(folder.path(), LATE).await;
    hive.ready("a", "").await;
    tokio::join!(hive.jobs.shutdown(), hive.workers.clone().shutdown());

    for _ in 0..2 {
        let hive = Hive::whose_workers_sleep(folder.path(), LATE).await;
        hive.workers.restore(&hive.jobs);
        let worker = hive.until(WorkerState::Ready).await;
        assert_eq!((worker.asleep, worker.job_id), (true, None));
        assert!(processes(folder.path()).await.is_empty());
        // Also when it ends before anybody asked
        tokio::join!(hive.jobs.shutdown(), hive.workers.clone().shutdown());
        assert_eq!(hive.listed(), [cpu("a")]);
    }

    let hive = Hive::whose_workers_sleep(folder.path(), LATE).await;
    hive.workers.restore(&hive.jobs);
    let id = hive.until(WorkerState::Ready).await.id;
    assert_eq!(hive.answer(&id, "Hello").await, "You said: Hello");
    assert!(!hive.infos()[0].asleep);
}

#[tokio::test]
async fn a_worker_that_can_not_wake_up_fails_the_request_and_not_itself() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::whose_workers_sleep(folder.path(), SOON).await;
    let card = folder.path().join("card");
    let id = hive.ready("a", &format!("card {}", card.display())).await;
    hive.until_asleep(&id).await;

    // Another program, this one, has the card.
    std::fs::write(&card, std::process::id().to_string()).unwrap();
    let (first, second) = tokio::join!(hive.ask(&id, "Hello"), hive.ask(&id, "Hello"));
    for error in [failure(first).await, failure(second).await] {
        assert_eq!(error.code, ErrorCode::Unavailable);
        assert!(error.message.contains("could not load its model again") && error.message.contains("out of memory"), "{error}");
    }
    let [worker] = &hive.infos()[..] else { panic!("{:?}", hive.infos()) };
    assert_eq!((worker.state, worker.asleep, worker.active), (WorkerState::Ready, true, 0));
    assert!(worker.reason.as_deref().unwrap().contains("out of memory"));
    // Nobody asks, so it does not try.
    sleep(Duration::from_millis(200)).await;
    assert!(processes(folder.path()).await.is_empty());

    std::fs::remove_file(&card).unwrap();
    assert_eq!(hive.answer(&id, "Hello").await, "You said: Hello");
    assert_eq!(hive.infos()[0].reason, None);
    // One that crashes while it is awake did fail.
    assert_eq!(failure(hive.ask(&id, "die").await).await.code, ErrorCode::Unavailable);
    assert!(!hive.until(WorkerState::Failed).await.asleep);
}

#[tokio::test]
async fn a_cancel_or_stop_during_the_wake_ends_the_wait() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::whose_workers_sleep(folder.path(), SOON).await;
    let id = hive.ready("a", "").await;
    hive.until_asleep(&id).await;
    std::fs::write(folder.path().join("models/a/model.gguf"), "endless").unwrap();

    let (mut cancelled, stopped) = (hive.ask(&id, "Hello").await, hive.ask(&id, "Hello").await);
    until_a_process(folder.path()).await;
    let since = Instant::now();
    assert!(matches!(cancelled.cancel().await, Ok(Cancel::Ended(JobEvent::Cancelled))));
    assert_eq!(hive.infos()[0].active, 1);
    hive.stop(&id).await.unwrap();
    assert_eq!(failure(stopped).await.code, ErrorCode::Unavailable);
    assert!(since.elapsed() < SHORT.stuck, "{:?}", since.elapsed());
    assert_eq!((hive.infos(), hive.listed(), processes(folder.path()).await), (vec![], vec![], vec![]));
}

#[tokio::test]
async fn an_idle_worker_makes_room_for_one_that_does_not_fit() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::whose_workers_sleep(folder.path(), LATE).await;
    let card = format!("card {}", folder.path().join("card").display());
    let first = hive.ready("a", &card).await;
    let asleep = |hive: &Hive| hive.infos().into_iter().map(|worker| worker.asleep).collect::<Vec<_>>();

    // For a new worker, and then for one that wakes up
    let second = hive.ready("b", &card).await;
    assert_eq!(asleep(&hive), [true, false]);
    assert_eq!(hive.answer(&first, "Hello").await, "You said: Hello");
    assert_eq!(asleep(&hive), [false, true]);

    // Not one that answers
    let mut answer = hive.ask(&first, "for ever").await;
    answer.next().await.unwrap();
    let error = failure(hive.ask(&second, "Hello").await).await;
    assert!(error.message.contains("out of memory"), "{error}");
    assert!(answer.next().await.unwrap().is_some());
    answer.cancel().await.unwrap();

    // When there is no memory for the answer itself, the next one has it.
    assert_eq!(hive.answer(&second, "Hello").await, "You said: Hello");
    let third = hive.ready("d", "").await;
    assert!(failure(hive.ask(&third, "too long").await).await.message.contains("out of memory"));
    assert_eq!(asleep(&hive), [true, true, false]);
    hive.stop(&third).await.unwrap();
    assert_eq!(hive.answer(&first, "Hello").await, "You said: Hello");

    // Nor for another reason than memory
    let error = failure(hive.load("c", "broken").await).await;
    assert!(error.message.contains("The model is broken"), "{error}");
    assert_eq!(asleep(&hive)[..2], [false, true]);
}

/// One whose process has not ended yet still has its memory.
#[tokio::test]
async fn a_worker_that_is_falling_asleep_is_waited_for() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::whose_workers_sleep(folder.path(), LATE).await;
    let card = format!("card {}", folder.path().join("card").display());
    // Its process ends only after the time that a stop takes.
    let first = hive.ready("a", &format!("deaf {card}")).await;
    let rest = find(&hive.workers.table.borrow(), &first).unwrap().rest.clone();
    rest.notify_one();
    hive.until_workers(|workers| workers[0].asleep).await;
    assert_eq!(processes(folder.path()).await.len(), 1);

    hive.ready("b", &card).await;
    assert!(hive.infos()[0].asleep);
}

#[test]
fn a_full_device_is_known_by_the_words_of_its_driver() {
    for full in [
        r#"Error: Could not load the llama model: DriverError(CUDA_ERROR_OUT_OF_MEMORY, "out of memory")"#,
        "Error: Metal error Failed to create metal resource: Buffer",
        "Insufficient Memory (00000008:kIOGPUCommandBufferCallbackErrorOutOfMemory)",
    ] {
        assert!(lacks_memory(full), "{full}");
    }
    assert!(!lacks_memory("Error: The model is broken"));
}

#[tokio::test]
async fn a_worker_that_may_not_sleep_makes_no_room() {
    let folder = tempfile::tempdir().unwrap();
    let hive = Hive::new(folder.path()).await;
    let card = format!("card {}", folder.path().join("card").display());
    hive.ready("a", &card).await;
    assert!(failure(hive.load("b", &card).await).await.message.contains("out of memory"));
    assert!(!hive.infos()[0].asleep);
}

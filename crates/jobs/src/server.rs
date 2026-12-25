use crate::ClientError;
use futures::{future::join_all, FutureExt, Stream};
use rbee_contract::{ErrorCode, JobError, JobEvent};
use serde::Serialize;
use serde_json::Value;
use std::any::Any;
use std::collections::{HashMap, VecDeque};
use std::future::Future;
use std::panic::AssertUnwindSafe;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::watch;
use tokio::time::{sleep, sleep_until, timeout, Instant};
use tokio_util::sync::CancellationToken;

const PROGRESS_INTERVAL: Duration = Duration::from_secs(1);
/// How long a cancel or a shutdown waits for the work to stop
const STOP_LIMIT: Duration = Duration::from_secs(10);
/// How long a [`Policy::WhileWatched`] job runs without a reader
const UNWATCHED_LIMIT: Duration = Duration::from_secs(30);
const KEEP_FINISHED: Duration = Duration::from_secs(10 * 60);
const MAX_FINISHED: usize = 1000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Policy {
    /// Cancelled when nobody has read its stream for 30 s
    WhileWatched,
    /// Goes on without a reader
    ToEnd,
}

/// What a cancel brought about
#[derive(Debug, Clone, PartialEq)]
pub enum Cancel {
    /// The job is over, with this event. It may have ended otherwise just before the cancel.
    Ended(JobEvent),
    /// The work has not stopped yet. The job stays open until it has.
    Cancelling,
}

/// The jobs of one daemon
#[derive(Clone, Default)]
pub struct Jobs(Arc<Mutex<Table>>);

#[derive(Default)]
struct Table {
    jobs: HashMap<String, Arc<Job>>,
    /// Oldest first
    finished: VecDeque<String>,
    stopping: bool,
}

struct Job {
    log: watch::Sender<Log>,
    cancel: CancellationToken,
}

#[derive(Default)]
struct Log {
    events: Vec<JobEvent>,
    readers: usize,
    last_progress: Option<Instant>,
    /// The newest progress that came too soon after the last one
    held_progress: Option<JobEvent>,
    /// The daemon stops, nobody asked for a cancel
    stopping: bool,
}

impl Log {
    fn end(&self) -> Option<&JobEvent> {
        self.events.last().filter(|event| event.is_end())
    }

    fn push(&mut self, event: JobEvent) {
        if self.end().is_none() {
            self.events.push(event);
        }
    }

    fn release_progress(&mut self) {
        if let Some(event) = self.held_progress.take() {
            self.last_progress = Some(Instant::now());
            self.push(event);
        }
    }
}

impl Job {
    async fn end(&self) -> JobEvent {
        let mut log = self.log.subscribe();
        let log = log.wait_for(|log| log.end().is_some()).await.expect("the job holds the sender");
        log.end().expect("waited for it").clone()
    }

    async fn cancel_when_unwatched(&self) {
        let mut log = self.log.subscribe();
        loop {
            let _ = log.wait_for(|log| log.readers == 0 || log.end().is_some()).await;
            tokio::select! {
                _ = self.end() => return,
                _ = sleep(UNWATCHED_LIMIT) => return self.cancel.cancel(),
                _ = log.wait_for(|log| log.readers > 0) => {}
            }
        }
    }
}

/// What the work of a job gets: ways to report, and the signal to stop. Pass it on to tasks that report too.
#[derive(Clone)]
pub struct JobCtx {
    job: Arc<Job>,
    /// Id of the job
    pub id: String,
    /// Fires when the job is cancelled or the daemon stops. The work must then clean up and return an error.
    pub cancel: CancellationToken,
}

impl JobCtx {
    /// Text for people. At most one a second is sent; of the ones that come faster only the newest is.
    pub fn progress(&self, message: impl Into<String>) {
        self.report(JobEvent::Progress { message: message.into(), percent: None });
    }

    pub fn percent(&self, message: impl Into<String>, percent: f32) {
        self.report(JobEvent::Progress { message: message.into(), percent: Some(percent) });
    }

    /// A piece of generated text
    pub fn token(&self, text: impl Into<String>) {
        self.forward(JobEvent::Token { text: text.into() });
    }

    /// Whether the daemon stops and nobody asked for a cancel before
    pub fn is_stopping(&self) -> bool {
        self.job.log.borrow().stopping
    }

    pub(crate) fn forward(&self, event: JobEvent) {
        self.job.log.send_modify(|log| log.push(event));
    }

    fn report(&self, event: JobEvent) {
        let mut release_at = None;
        self.job.log.send_if_modified(|log| {
            let now = Instant::now();
            match log.last_progress.map(|last| last + PROGRESS_INTERVAL) {
                Some(next) if next > now => {
                    if log.held_progress.replace(event).is_none() {
                        release_at = Some(next);
                    }
                    false
                }
                _ => {
                    log.held_progress = Some(event);
                    log.release_progress();
                    true
                }
            }
        });
        if let Some(at) = release_at {
            let job = self.job.clone();
            tokio::spawn(async move {
                sleep_until(at).await;
                job.log.send_modify(Log::release_progress);
            });
        }
    }
}

impl Jobs {
    fn table(&self) -> MutexGuard<'_, Table> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn get(&self, id: &str) -> Option<Arc<Job>> {
        self.table().jobs.get(id).cloned()
    }

    /// Start `work` in its own task and return the job's id. `work` is never aborted.
    ///
    /// Put a [`JobError`] in the returned error to choose its code; any other error is [`ErrorCode::Internal`].
    pub fn start<T, F, W>(&self, policy: Policy, work: W) -> Result<String, JobError>
    where
        T: Serialize,
        F: Future<Output = anyhow::Result<T>> + Send + 'static,
        W: FnOnce(JobCtx) -> F + Send + 'static,
    {
        let id = format!("job-{}", uuid::Uuid::new_v4());
        let cancel = CancellationToken::new();
        let job = Arc::new(Job { log: watch::Sender::new(Log::default()), cancel: cancel.clone() });
        {
            let mut table = self.table();
            if table.stopping {
                return Err(JobError::new(ErrorCode::Unavailable, "This program is stopping."));
            }
            table.jobs.insert(id.clone(), job.clone());
        }
        if policy == Policy::WhileWatched {
            let job = job.clone();
            tokio::spawn(async move { job.cancel_when_unwatched().await });
        }
        let (jobs, job_id) = (self.clone(), id.clone());
        tokio::spawn(async move {
            run(&job, &job_id, work).await;
            drop(job);
            jobs.keep_finished(&job_id).await;
        });
        Ok(id)
    }

    async fn keep_finished(&self, id: &str) {
        {
            let mut table = self.table();
            table.finished.push_back(id.to_string());
            if table.finished.len() > MAX_FINISHED {
                if let Some(oldest) = table.finished.pop_front() {
                    table.jobs.remove(&oldest);
                }
            }
        }
        sleep(KEEP_FINISHED).await;
        let mut table = self.table();
        table.finished.retain(|finished| finished != id);
        table.jobs.remove(id);
    }

    /// The events of a job after the first `after`, each with its number, until its end. `None` for an unknown job.
    pub(crate) fn events(
        &self,
        id: &str,
        after: usize,
    ) -> Option<impl Stream<Item = (usize, JobEvent)>> {
        let reader = Reader::new(self.get(id)?);
        let mut log = reader.0.log.subscribe();
        let mut read = after.min(log.borrow().events.len());
        Some(async_stream::stream! {
            let _reader = reader;
            loop {
                let events = match log.wait_for(|log| log.events.len() > read || log.end().is_some()).await {
                    Ok(log) => log.events[read..].to_vec(),
                    Err(_) => return,
                };
                if events.is_empty() {
                    return;
                }
                for event in events {
                    read += 1;
                    yield (read, event);
                }
            }
        })
    }

    /// Cancel a job and wait up to 10 s for its work to stop. `None` for an unknown job.
    pub async fn cancel(&self, id: &str) -> Option<Cancel> {
        let job = self.get(id)?;
        job.cancel.cancel();
        let end = timeout(STOP_LIMIT, job.end()).await;
        Some(end.map_or(Cancel::Cancelling, Cancel::Ended))
    }

    /// Whether the job is told to stop, or no longer known
    pub fn is_cancelled(&self, id: &str) -> bool {
        self.get(id).is_none_or(|job| job.cancel.is_cancelled())
    }

    /// Refuse new jobs, stop the running ones and wait up to 10 s for them. Work that goes on after that ends with the
    /// process, so its readers are told that it failed.
    pub async fn shutdown(&self) {
        let jobs: Vec<Arc<Job>> = {
            let mut table = self.table();
            table.stopping = true;
            table.jobs.values().cloned().collect()
        };
        for job in &jobs {
            job.log.send_modify(|log| log.stopping = !job.cancel.is_cancelled());
            job.cancel.cancel();
        }
        let _ = timeout(STOP_LIMIT, join_all(jobs.iter().map(|job| job.end()))).await;
        for job in &jobs {
            job.log.send_modify(|log| log.push(JobEvent::Failed(stopped_before_done())));
        }
    }
}

/// Counts as a reader of the job while it lives
struct Reader(Arc<Job>);

impl Reader {
    fn new(job: Arc<Job>) -> Self {
        job.log.send_modify(|log| log.readers += 1);
        Self(job)
    }
}

impl Drop for Reader {
    fn drop(&mut self) {
        self.0.log.send_modify(|log| log.readers -= 1);
    }
}

async fn run<T, F, W>(job: &Arc<Job>, id: &str, work: W)
where
    T: Serialize,
    F: Future<Output = anyhow::Result<T>>,
    W: FnOnce(JobCtx) -> F,
{
    let ctx = JobCtx { job: job.clone(), id: id.to_string(), cancel: job.cancel.clone() };
    let work = async { Ok(serde_json::to_value(work(ctx).await?)?) };
    let outcome = AssertUnwindSafe(work).catch_unwind().await;
    job.log.send_modify(|log| {
        log.release_progress();
        let end = end_of(outcome, job.cancel.is_cancelled(), log.stopping);
        end.into_iter().for_each(|event| log.push(event));
    });
}

fn stopped_before_done() -> JobError {
    JobError::new(ErrorCode::Unavailable, "The program that ran this job stopped before it was done.")
}

/// The last events of a job whose work returned or panicked
fn end_of(
    outcome: Result<anyhow::Result<Value>, Box<dyn Any + Send>>,
    cancelled: bool,
    stopping: bool,
) -> Vec<JobEvent> {
    let error = match outcome {
        Ok(Ok(value)) => return vec![JobEvent::Result { value }, JobEvent::Done],
        Ok(Err(_)) if stopping => stopped_before_done(),
        Ok(Err(error)) if cancelled && !ended_elsewhere(&error) => {
            return vec![JobEvent::Cancelled]
        }
        Ok(Err(error)) => job_error(&error),
        Err(panic) => {
            let text = panic
                .downcast_ref::<String>()
                .map(String::as_str)
                .or(panic.downcast_ref::<&str>().copied());
            JobError::new(
                ErrorCode::Internal,
                format!("The job crashed: {}", text.unwrap_or("no reason given")),
            )
        }
    };
    vec![JobEvent::Failed(error)]
}

/// Whether this is how a job on another program ended, or that its end is not known. Only that program can say that its
/// work was cancelled.
fn ended_elsewhere(error: &anyhow::Error) -> bool {
    error.downcast_ref::<ClientError>().is_some_and(|error| *error != ClientError::Cancelled)
}

/// The error with its whole chain, and the code of the [`JobError`] or [`ClientError`] in it
fn job_error(error: &anyhow::Error) -> JobError {
    let code = match (error.downcast_ref::<JobError>(), error.downcast_ref::<ClientError>()) {
        (Some(error), _) => error.code,
        (None, Some(error)) => error.code(),
        (None, None) => ErrorCode::Internal,
    };
    JobError::new(code, format!("{error:#}"))
}

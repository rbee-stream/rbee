//! The thread that owns the model: it loads it, warms it up, and then answers one request at a time

use crate::sampling::SamplingConfig;
use anyhow::{anyhow, bail, Context, Result};
use rbee_contract::{ErrorCode, InferReport, Input, JobError};
use rbee_jobs::JobCtx;
use std::io::{Read, Seek, SeekFrom};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use tokio::sync::{mpsc, oneshot, watch, OwnedSemaphorePermit, Semaphore};
use tokio_util::sync::CancellationToken;

/// How many requests may wait for the one that runs
pub const MAX_WAITING: usize = 32;
/// Loading runs here and not on the main thread, so it gets as much stack as that has
const STACK: usize = 8 << 20;

/// A loaded model
pub trait Engine {
    /// Generate an answer: give its text to `ctx`, mark `progress` at each step, and return an error soon after
    /// `ctx.cancel` fires.
    fn answer(
        &mut self,
        input: Input,
        config: &SamplingConfig,
        ctx: &JobCtx,
        progress: &Progress,
    ) -> Result<InferReport>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Phase {
    Loading,
    Ready,
    Busy,
}

/// What the engine thread does, and when it last got on with it
#[derive(Clone)]
pub struct Progress(pub(crate) watch::Sender<(Phase, Instant)>);

impl Default for Progress {
    fn default() -> Self {
        Self(watch::Sender::new((Phase::Loading, Instant::now())))
    }
}

impl Progress {
    /// The work got a step further
    pub fn mark(&self) {
        self.0.send_modify(|(_, last)| *last = Instant::now());
    }

    fn enter(&self, phase: Phase) {
        self.0.send_replace((phase, Instant::now()));
    }

    /// The phase, and the time since the last step
    pub(crate) fn read(&self) -> (Phase, Duration) {
        let (phase, last) = *self.0.borrow();
        (phase, last.elapsed())
    }

    pub(crate) fn is_loading(&self) -> bool {
        self.read().0 == Phase::Loading
    }

    /// Wait until no answer runs
    pub(crate) async fn until_free(&self) {
        let _ = self.0.subscribe().wait_for(|(phase, _)| *phase != Phase::Busy).await;
    }
}

/// Marks the progress at each read of a model file
pub struct ProgressReader<R> {
    reader: R,
    progress: Progress,
}

impl<R> ProgressReader<R> {
    /// A tensor can be larger than a slow disk reads in minutes
    const LARGEST_READ: usize = 8 << 20;

    pub fn new(reader: R, progress: Progress) -> Self {
        Self { reader, progress }
    }
}

impl<R: Read> Read for ProgressReader<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let largest = buffer.len().min(Self::LARGEST_READ);
        let read = self.reader.read(&mut buffer[..largest])?;
        self.progress.mark();
        Ok(read)
    }
}

impl<R: Seek> Seek for ProgressReader<R> {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        self.reader.seek(position)
    }
}

/// One answer to generate. Its job ends when the engine reports to `outcome`, or drops it.
pub(crate) struct Request {
    input: Input,
    config: SamplingConfig,
    ctx: JobCtx,
    outcome: oneshot::Sender<Result<InferReport>>,
    /// Free again as soon as the request no longer waits
    place: OwnedSemaphorePermit,
}

/// A request until the engine takes it, or its job does because it no longer wants an answer
pub(crate) type Waiting = Arc<Mutex<Option<Request>>>;

fn take(waiting: &Waiting) -> Option<Request> {
    waiting.lock().unwrap_or_else(PoisonError::into_inner).take()
}

/// Where requests wait for the engine
#[derive(Clone)]
pub(crate) struct Queue {
    waiting: mpsc::UnboundedSender<Waiting>,
    places: Arc<Semaphore>,
    /// Fires when the worker stops; then no request that still waits is answered
    stopping: CancellationToken,
}

impl Queue {
    /// The queue, and the end the engine reads
    pub(crate) fn new(stopping: CancellationToken) -> (Self, mpsc::UnboundedReceiver<Waiting>) {
        let (waiting, requests) = mpsc::unbounded_channel();
        (Self { waiting, places: Arc::new(Semaphore::new(MAX_WAITING)), stopping }, requests)
    }

    /// A place to wait, if one is free
    pub(crate) fn place(&self) -> Option<OwnedSemaphorePermit> {
        self.places.clone().try_acquire_owned().ok()
    }

    /// Wait for the engine to generate this. Returns after the engine has let go of the request.
    pub(crate) async fn answer(
        &self,
        place: OwnedSemaphorePermit,
        input: Input,
        config: SamplingConfig,
        ctx: JobCtx,
    ) -> Result<InferReport> {
        let cancel = ctx.cancel.clone();
        let (outcome, mut my_outcome) = oneshot::channel();
        let request = Arc::new(Mutex::new(Some(Request { input, config, ctx, outcome, place })));
        self.waiting.send(request.clone()).map_err(|_| anyhow!("The engine has stopped"))?;

        tokio::select! {
            outcome = &mut my_outcome => return outcome.context("The engine has stopped")?,
            _ = cancel.cancelled() => if take(&request).is_some() {
                bail!("Cancelled before its turn")
            },
            _ = self.stopping.cancelled() => if take(&request).is_some() {
                bail!(JobError::new(ErrorCode::Unavailable, "This worker is stopping"))
            },
        }
        my_outcome.await.context("The engine has stopped")?
    }
}

/// Start the thread that loads the model and then answers `requests`. It ends only when it failed, and then gives the
/// reason, or nothing when it panicked.
pub(crate) fn start<E: Engine>(
    load: impl FnOnce(&Progress) -> Result<E> + Send + 'static,
    progress: Progress,
    mut requests: mpsc::UnboundedReceiver<Waiting>,
) -> Result<oneshot::Receiver<anyhow::Error>> {
    let (failed, failure) = oneshot::channel();
    let work = move || {
        let start = Instant::now();
        let mut engine = match load(&progress) {
            Ok(engine) => engine,
            Err(error) => {
                let _ = failed.send(error);
                return;
            }
        };
        progress.enter(Phase::Ready);
        tracing::info!("Ready after {:.1} s", start.elapsed().as_secs_f32());
        while let Some(waiting) = requests.blocking_recv() {
            if let Some(request) = take(&waiting) {
                run(&mut engine, request, &progress);
            }
        }
    };
    std::thread::Builder::new().name("engine".into()).stack_size(STACK).spawn(work)?;
    Ok(failure)
}

fn run(engine: &mut impl Engine, request: Request, progress: &Progress) {
    let Request { input, config, ctx, outcome, place } = request;
    drop(place);
    progress.enter(Phase::Busy);
    // The model is still usable after a panic: every answer starts by resetting the KV cache.
    let answer = catch_unwind(AssertUnwindSafe(|| engine.answer(input, &config, &ctx, progress)));
    let answer = answer.unwrap_or_else(|panic| {
        let text = panic.downcast_ref::<String>().map(String::as_str);
        let text = text.or(panic.downcast_ref::<&str>().copied()).unwrap_or("unknown panic");
        Err(anyhow!("generation panicked: {text}"))
    });
    match &answer {
        Ok(report) => tracing::info!(?report, "Generation finished"),
        Err(_) if ctx.cancel.is_cancelled() => tracing::info!("Generation cancelled"),
        Err(error) => tracing::error!("Generation failed: {error:#}"),
    }
    progress.enter(Phase::Ready);
    let _ = outcome.send(answer);
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    #[test]
    fn a_large_read_is_marked_in_parts_and_gives_all_bytes() {
        let progress = Progress::default();
        let mut marks = progress.0.subscribe();
        let bytes: Vec<u8> = (0..20 << 20).map(|i| (i % 251) as u8).collect();
        let mut reader = ProgressReader::new(Cursor::new(&bytes), progress);

        let mut start = vec![0; 9 << 20];
        assert_eq!(reader.read(&mut start).unwrap(), 8 << 20);
        assert!(marks.has_changed().unwrap());
        marks.mark_unchanged();

        reader.seek(SeekFrom::Start(0)).unwrap();
        assert!(!marks.has_changed().unwrap());
        let mut all = vec![0; bytes.len()];
        reader.read_exact(&mut all).unwrap();
        assert!(all == bytes);
    }
}

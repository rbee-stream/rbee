use crate::http::{PROTOCOL_HEADER, VERSION_HEADER};
use crate::{Cancel, JobCtx};
use anyhow::Context;
use eventsource_stream::{Event, EventStreamError, Eventsource};
use futures::{stream, Stream, StreamExt};
use rbee_contract::{ErrorCode, JobAccepted, JobError, JobEvent, PROTOCOL};
use reqwest::{RequestBuilder, Response, StatusCode};
use serde::{de::DeserializeOwned, Serialize};
use serde_json::Value;
use std::pin::Pin;
use std::time::Duration;
use tokio::time::{sleep, timeout};

const CONNECT_LIMIT: Duration = Duration::from_secs(5);
/// For the answer to a POST, and for the headers of a stream
const ANSWER_LIMIT: Duration = Duration::from_secs(15);
/// The server may wait 10 s for the work to stop
const CANCEL_LIMIT: Duration = Duration::from_secs(20);
/// A server sends at least a comment every 10 s
const SILENCE_LIMIT: Duration = Duration::from_secs(30);
/// Attempts to go on with a cut stream before it counts as lost
const RECONNECTS: u32 = 3;
const RECONNECT_PAUSE: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ClientError {
    #[error("Could not reach {name} at {url}: {cause}")]
    Unreachable { name: String, url: String, cause: String },
    #[error("{}", other_version(.name, *.protocol, .theirs, .ours, .update))]
    OtherVersion {
        name: String,
        /// Its protocol number
        protocol: u32,
        /// Its version
        theirs: String,
        /// Version of this program
        ours: String,
        /// The command that updates it
        update: String,
    },
    #[error("{name} refused the request ({status}): {message}")]
    Refused { name: String, status: u16, message: String },
    #[error("{0}")]
    Failed(JobError),
    #[error("Cancelled")]
    Cancelled,
    #[error("Lost the connection to {name}")]
    ConnectionLost { name: String },
    #[error("This program stopped, but the job goes on at {name}.")]
    LeftRunning { name: String },
}

impl ClientError {
    /// How a job that depends on the other program fails
    pub fn code(&self) -> ErrorCode {
        match self {
            Self::Failed(error) => error.code,
            Self::Refused { status: 400, .. } => ErrorCode::InvalidRequest,
            Self::Refused { status: 404, .. } => ErrorCode::NotFound,
            Self::Refused { status: 409, .. } => ErrorCode::Conflict,
            Self::Refused { status: 503, .. } => ErrorCode::Unavailable,
            Self::Refused { .. } => ErrorCode::Internal,
            Self::Unreachable { .. }
            | Self::OtherVersion { .. }
            | Self::Cancelled
            | Self::ConnectionLost { .. }
            | Self::LeftRunning { .. } => ErrorCode::Unavailable,
        }
    }
}

fn other_version(name: &str, protocol: u32, theirs: &str, ours: &str, update: &str) -> String {
    let advice = if protocol < PROTOCOL {
        format!("Update it with: {update}")
    } else {
        "Update this one.".into()
    };
    format!("{name} is version {theirs} and this program {ours}; they do not understand each other. {advice}")
}

/// Starts jobs on another rbee program
#[derive(Debug, Clone)]
pub struct JobClient {
    /// From [`JobClient::http`]; share it, so that connections are used again
    pub http: reqwest::Client,
    pub base_url: String,
    pub token: Option<String>,
    /// The other program, for messages: "hive 'pc'"
    pub name: String,
    /// The command that updates it
    pub update: String,
    /// Version of this program
    pub version: &'static str,
}

impl JobClient {
    pub fn http() -> reqwest::Client {
        reqwest::Client::builder()
            .connect_timeout(CONNECT_LIMIT)
            .build()
            .expect("the TLS setup is fixed at build time")
    }

    /// Start a job and open its stream.
    pub async fn start(&self, operation: &impl Serialize) -> Result<RemoteJob, ClientError> {
        let post = async {
            let answer = self.send(self.http.post(self.url("/v1/jobs")).json(operation)).await?;
            answer.json::<JobAccepted>().await.map_err(|error| self.unreachable(error))
        };
        let accepted = self.in_time(ANSWER_LIMIT, post).await?;
        let mut job = RemoteJob {
            client: self.clone(),
            id: accepted.job_id,
            events: stream::empty().boxed(),
            last_id: String::new(),
            cuts: 0,
            cancel_asked: false,
            let_go: false,
            at_stop: AtStop::Cancel,
            ended: false,
        };
        job.open().await?;
        Ok(job)
    }

    /// Open the event stream at `path`. Also tells the version of the other program.
    pub async fn events(
        &self,
        path: &str,
    ) -> Result<(String, impl Stream<Item = Result<Event, StreamError>> + Send), ClientError> {
        let answer = self.in_time(ANSWER_LIMIT, self.send(self.http.get(self.url(path)))).await?;
        Ok((version_of(&answer), sse_events(answer)))
    }

    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base_url.trim_end_matches('/'))
    }

    fn unreachable(&self, cause: impl Into<anyhow::Error>) -> ClientError {
        let cause = format!("{:#}", cause.into());
        ClientError::Unreachable { name: self.name.clone(), url: self.base_url.clone(), cause }
    }

    async fn in_time<T>(
        &self,
        limit: Duration,
        request: impl std::future::Future<Output = Result<T, ClientError>>,
    ) -> Result<T, ClientError> {
        let late = || self.unreachable(anyhow::anyhow!("no answer in {} s", limit.as_secs()));
        timeout(limit, request).await.unwrap_or_else(|_| Err(late()))
    }

    /// Send a request; the answer is one of this protocol and not a refusal.
    async fn send(&self, request: RequestBuilder) -> Result<Response, ClientError> {
        let request = match &self.token {
            Some(token) => request.bearer_auth(token),
            None => request,
        };
        let answer = request.send().await.map_err(|error| self.unreachable(error.without_url()))?;
        self.check_version(&answer)?;
        if answer.status().is_success() {
            return Ok(answer);
        }
        let status = answer.status().as_u16();
        let body = answer.text().await.unwrap_or_default();
        let message = serde_json::from_str::<Value>(&body)
            .ok()
            .and_then(|body| Some(body["message"].as_str()?.to_string()));
        Err(ClientError::Refused {
            name: self.name.clone(),
            status,
            message: message.unwrap_or(body),
        })
    }

    fn check_version(&self, answer: &Response) -> Result<(), ClientError> {
        match header(answer, PROTOCOL_HEADER).and_then(|number| number.parse().ok()) {
            Some(PROTOCOL) => Ok(()),
            Some(protocol) => Err(ClientError::OtherVersion {
                name: self.name.clone(),
                protocol,
                theirs: version_of(answer),
                ours: self.version.to_string(),
                update: self.update.clone(),
            }),
            None => {
                let status = answer.status();
                Err(self.unreachable(anyhow::anyhow!("something else answers there ({status})")))
            }
        }
    }

    async fn cancel(&self, id: &str) -> Result<Cancel, ClientError> {
        let delete = async {
            let answer = self.send(self.http.delete(self.url(&format!("/v1/jobs/{id}")))).await?;
            if answer.status() == StatusCode::ACCEPTED {
                return Ok(Cancel::Cancelling);
            }
            answer.json().await.map(Cancel::Ended).map_err(|error| self.unreachable(error))
        };
        self.in_time(CANCEL_LIMIT, delete).await
    }
}

fn header<'a>(answer: &'a Response, name: &str) -> Option<&'a str> {
    answer.headers().get(name)?.to_str().ok()
}

fn version_of(answer: &Response) -> String {
    header(answer, VERSION_HEADER).unwrap_or("unknown").to_string()
}

/// What happens to a job there when this program stops while it relays it
enum AtStop {
    Cancel,
    Leave,
    Await,
}

/// A job on another program. Dropping it before its end cancels it there, unless a stop of this program left it.
pub struct RemoteJob {
    client: JobClient,
    id: String,
    events: Pin<Box<dyn Stream<Item = Result<Event, StreamError>> + Send>>,
    last_id: String,
    /// Times the stream was cut since the last event
    cuts: u32,
    cancel_asked: bool,
    /// The other program answered the cancel, or the job was left running there
    let_go: bool,
    at_stop: AtStop,
    ended: bool,
}

impl RemoteJob {
    /// Leave the job running there when this program stops while it relays it. A cancel still cancels it there.
    pub fn outliving_a_stop(mut self) -> Self {
        self.at_stop = AtStop::Leave;
        self
    }

    /// Follow the job to its end when this program stops while it relays it, because the other program is told to stop
    /// too and ends the job itself. A cancel still cancels it there.
    pub fn ending_with_a_stop(mut self) -> Self {
        self.at_stop = AtStop::Await;
        self
    }

    async fn open(&mut self) -> Result<(), ClientError> {
        let mut request =
            self.client.http.get(self.client.url(&format!("/v1/jobs/{}/stream", self.id)));
        if !self.last_id.is_empty() {
            request = request.header("last-event-id", &self.last_id);
        }
        let answer = self.client.in_time(ANSWER_LIMIT, self.client.send(request)).await?;
        self.events = sse_events(answer).boxed();
        Ok(())
    }

    /// The next event; `None` when the job is done. A job that ended otherwise is an error. A call may be dropped.
    pub async fn next(&mut self) -> Result<Option<JobEvent>, ClientError> {
        if self.ended {
            return Ok(None);
        }
        loop {
            match self.events.next().await {
                Some(Ok(event)) => {
                    self.last_id = event.id;
                    self.cuts = 0;
                    return self.read(&event.data);
                }
                Some(Err(StreamError::Silent)) => return Err(self.lost()),
                Some(Err(StreamError::Cut)) | None => self.reconnect().await?,
            }
        }
    }

    fn read(&mut self, data: &str) -> Result<Option<JobEvent>, ClientError> {
        let event = serde_json::from_str::<JobEvent>(data).map_err(|error| {
            let message =
                format!("{} sent an event this program can not read: {error}", self.client.name);
            ClientError::Failed(JobError::new(ErrorCode::Internal, message))
        })?;
        self.ended = event.is_end();
        match event {
            JobEvent::Done => Ok(None),
            JobEvent::Failed(error) => Err(ClientError::Failed(error)),
            JobEvent::Cancelled if self.cancel_asked => Err(ClientError::Cancelled),
            JobEvent::Cancelled => {
                let message = format!("The job was stopped on {}.", self.client.name);
                Err(ClientError::Failed(JobError::new(ErrorCode::Unavailable, message)))
            }
            event => Ok(Some(event)),
        }
    }

    fn lost(&self) -> ClientError {
        ClientError::ConnectionLost { name: self.client.name.clone() }
    }

    async fn reconnect(&mut self) -> Result<(), ClientError> {
        while self.cuts < RECONNECTS {
            self.cuts += 1;
            sleep(RECONNECT_PAUSE).await;
            match self.open().await {
                Ok(()) => return Ok(()),
                // It restarted, or runs something else now: the job is gone.
                Err(ClientError::Refused { .. } | ClientError::OtherVersion { .. }) => break,
                Err(_) => {}
            }
        }
        Err(self.lost())
    }

    /// Follow the job to its end and return its result; `on_event` gets the events before it.
    pub async fn finish<T: DeserializeOwned>(
        mut self,
        mut on_event: impl FnMut(JobEvent),
    ) -> Result<T, ClientError> {
        let mut result = Value::Null;
        while let Some(event) = self.next().await? {
            match event {
                JobEvent::Result { value } => result = value,
                event => on_event(event),
            }
        }
        serde_json::from_value(result).map_err(|error| {
            let message =
                format!("{} sent a result this program can not read: {error}", self.client.name);
            ClientError::Failed(JobError::new(ErrorCode::Internal, message))
        })
    }

    /// Follow the job as the work of a job here: its events go on unchanged, and a cancel here cancels it there.
    /// So does a stop of this program, except after [`RemoteJob::outliving_a_stop`] and
    /// [`RemoteJob::ending_with_a_stop`].
    pub async fn relay(mut self, ctx: &JobCtx) -> anyhow::Result<Value> {
        let outcome = self.follow(ctx).await;
        let left = matches!(outcome, Err(ClientError::LeftRunning { .. }));
        if ctx.cancel.is_cancelled() && !self.ended && !left {
            let name = &self.client.name;
            return outcome.with_context(|| {
                format!("{name} did not confirm the cancel, so the job may still run there")
            });
        }
        Ok(outcome?)
    }

    async fn follow(&mut self, ctx: &JobCtx) -> Result<Value, ClientError> {
        let mut result = Value::Null;
        let mut asked_to_end = false;
        loop {
            let event = tokio::select! {
                event = self.next() => event?,
                _ = ctx.cancel.cancelled(), if !asked_to_end => {
                    asked_to_end = true;
                    match self.at_stop {
                        AtStop::Leave if ctx.is_stopping() => {
                            self.let_go = true;
                            return Err(ClientError::LeftRunning { name: self.client.name.clone() });
                        }
                        AtStop::Await if ctx.is_stopping() => {}
                        _ => drop(self.cancel().await?),
                    }
                    continue;
                }
            };
            match event {
                Some(JobEvent::Result { value }) => result = value,
                Some(event) => ctx.forward(event),
                None => return Ok(result),
            }
        }
    }

    /// Cancel the job there. Its stream goes on until the work has stopped.
    pub async fn cancel(&mut self) -> Result<Cancel, ClientError> {
        self.cancel_asked = true;
        let answer = self.client.cancel(&self.id).await?;
        self.let_go = true;
        Ok(answer)
    }
}

impl Drop for RemoteJob {
    fn drop(&mut self) {
        if self.ended || self.let_go {
            return;
        }
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            let (client, id) = (self.client.clone(), std::mem::take(&mut self.id));
            runtime.spawn(async move {
                let _ = client.cancel(&id).await;
            });
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum StreamError {
    #[error("the connection was cut")]
    Cut,
    #[error("no data for {} s", SILENCE_LIMIT.as_secs())]
    Silent,
}

/// The server-sent events of an answer. Ends with an error when it is cut, or when nothing arrives for 30 s, not even
/// a comment.
pub fn sse_events(answer: Response) -> impl Stream<Item = Result<Event, StreamError>> + Send {
    let bytes = stream::unfold(answer, |mut answer| async {
        match timeout(SILENCE_LIMIT, answer.chunk()).await {
            Ok(Ok(Some(bytes))) => Some((Ok(bytes), answer)),
            Ok(Ok(None)) => None,
            Ok(Err(_)) => Some((Err(StreamError::Cut), answer)),
            Err(_) => Some((Err(StreamError::Silent), answer)),
        }
    });
    bytes.eventsource().map(|event| {
        event.map_err(|error| match error {
            EventStreamError::Transport(error) => error,
            EventStreamError::Utf8(_) | EventStreamError::Parser(_) => StreamError::Cut,
        })
    })
}

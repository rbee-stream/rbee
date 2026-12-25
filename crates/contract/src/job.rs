use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::time::Duration;

/// Number of the protocol between rbee programs. Raise it in every commit that changes a message or a worker argument.
pub const PROTOCOL: u32 = 10;

/// Header with the [`PROTOCOL`] of the sender, in requests and answers. Other clients leave it out.
pub const PROTOCOL_HEADER: &str = "x-rbee-protocol";

/// Header with the version of the program that answers
pub const VERSION_HEADER: &str = "x-rbee-version";

/// A stream without an event gets a comment after this time, so that its reader can tell it from a lost connection.
pub const PULSE: Duration = Duration::from_secs(10);

/// How long the answer to a cancel waits for the work to stop
pub const CANCEL_WAIT: Duration = Duration::from_secs(10);

/// Answer to `POST /v1/jobs`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct JobAccepted {
    pub job_id: String,
    /// Path of the job's event stream
    pub sse_url: String,
}

impl JobAccepted {
    pub fn new(job_id: String) -> Self {
        Self { sse_url: format!("/v1/jobs/{job_id}/stream"), job_id }
    }
}

/// One event of `GET /v1/jobs/{id}/stream`. The last one is `done`, `failed` or `cancelled`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum JobEvent {
    /// Text for people
    Progress {
        message: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        #[cfg_attr(feature = "ts", specta(optional))]
        percent: Option<f32>,
    },
    /// A piece of generated text
    Token {
        text: String,
    },
    Result {
        #[cfg_attr(feature = "ts", specta(type = Unknown))]
        value: Value,
    },
    Done,
    Failed(JobError),
    Cancelled,
}

impl JobEvent {
    pub fn is_end(&self) -> bool {
        matches!(self, Self::Done | Self::Failed(_) | Self::Cancelled)
    }
}

/// Why a job failed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct JobError {
    pub code: ErrorCode,
    pub message: String,
}

impl JobError {
    pub fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        Self { code, message: message.into() }
    }
}

impl std::fmt::Display for JobError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for JobError {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum ErrorCode {
    /// The request itself is wrong
    InvalidRequest,
    NotFound,
    /// It can not be done in the present state
    Conflict,
    /// Not now, or not here
    Unavailable,
    Internal,
}

impl ErrorCode {
    pub const ALL: [Self; 5] =
        [Self::InvalidRequest, Self::NotFound, Self::Conflict, Self::Unavailable, Self::Internal];

    /// (HTTP status, another worker may succeed)
    const fn meaning(self) -> (u16, bool) {
        match self {
            Self::InvalidRequest => (400, false),
            Self::NotFound => (404, false),
            Self::Conflict => (409, false),
            Self::Unavailable => (503, true),
            Self::Internal => (500, true),
        }
    }

    pub const fn http_status(self) -> u16 {
        self.meaning().0
    }

    pub const fn retry_elsewhere(self) -> bool {
        self.meaning().1
    }
}

/// Any JSON, `unknown` in TypeScript
#[cfg(feature = "ts")]
struct Unknown;

#[cfg(feature = "ts")]
impl specta::Type for Unknown {
    fn inline(_: &mut specta::TypeCollection, _: specta::Generics) -> specta::datatype::DataType {
        specta::datatype::DataType::Unknown
    }
}

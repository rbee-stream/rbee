use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Number of the protocol between rbee programs, sent as `x-rbee-protocol`. Raise it in every commit that changes a
/// message or a worker argument. A 0.1.x program sends none.
pub const PROTOCOL: u32 = 1;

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

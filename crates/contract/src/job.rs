use serde::{Deserialize, Serialize};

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

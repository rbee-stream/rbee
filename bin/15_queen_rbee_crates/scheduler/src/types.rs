// Scheduler types
use rbee_contract::InferRequest;

/// An inference to schedule
#[derive(Debug, Clone)]
pub struct JobRequest {
    /// Job ID for tracking
    pub job_id: String,
    /// What the worker gets
    pub infer: InferRequest,
}

/// Result of scheduling decision
#[derive(Debug, Clone)]
pub struct ScheduleResult {
    /// Hive the worker runs on
    pub hive_id: String,
    /// Selected worker ID
    pub worker_id: String,
    /// Worker base URL (e.g., "http://localhost:9001")
    pub worker_url: String,
    /// Worker port
    pub worker_port: u16,
    /// Model being served
    pub model: String,
    /// Device worker is using
    pub device: String,
}

/// Scheduler error types
#[derive(Debug, thiserror::Error)]
pub enum SchedulerError {
    /// No workers available for the requested model
    #[error("No available worker found for model '{model}'. Make sure a worker is running and its hive is connected to the queen.")]
    NoWorkersAvailable {
        /// Model that was requested
        model: String,
    },

    /// The model is a repository of which several files are running
    #[error("Workers serve several files of '{model}'. Ask for one of: {}", .files.join(", "))]
    SeveralModels {
        /// Repository that was requested
        model: String,
        /// Ids of the files that are running
        files: Vec<String>,
    },

    /// Worker communication failed
    #[error("Failed to communicate with worker: {0}")]
    WorkerCommunicationFailed(String),

    /// Worker returned an error
    #[error("Worker returned error {status}: {message}")]
    WorkerError {
        /// HTTP status code
        status: u16,
        /// Error message from worker
        message: String,
    },

    /// Failed to parse worker response
    #[error("Failed to parse worker response: {0}")]
    ParseError(String),

    /// Stream connection failed
    #[error("Failed to connect to worker stream: {0}")]
    StreamConnectionFailed(String),

    /// Stream read error
    #[error("Error reading stream: {0}")]
    StreamReadError(String),

    /// Generic error
    #[error("Worker sent no data for {0:?}")]
    IdleTimeout(std::time::Duration),

    #[error("Worker reported an error: {0}")]
    GenerationFailed(String),

    #[error("{0}")]
    Other(String),
}

impl From<anyhow::Error> for SchedulerError {
    fn from(err: anyhow::Error) -> Self {
        SchedulerError::Other(err.to_string())
    }
}

impl From<reqwest::Error> for SchedulerError {
    fn from(err: reqwest::Error) -> Self {
        SchedulerError::WorkerCommunicationFailed(err.to_string())
    }
}

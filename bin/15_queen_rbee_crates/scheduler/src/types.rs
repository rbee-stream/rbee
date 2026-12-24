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

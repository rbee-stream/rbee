/// Result of scheduling decision
#[derive(Debug, Clone)]
pub struct ScheduleResult {
    /// Hive the worker runs on
    pub hive_id: String,
    /// Address of that hive
    pub hive_url: String,
    /// Selected worker, by its name on the hive
    pub worker_id: String,
    /// Model being served
    pub model: String,
}

/// Result of scheduling decision
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ScheduleResult {
    /// Machine the worker runs on
    pub machine: String,
    /// Selected worker, by its name on that machine
    pub worker_id: String,
}

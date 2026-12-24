//! Shared job registry for managing inference job state
//!
//! **Category:** State Management
//! **Pattern:** Registry Pattern
//! **Standard:** See `/bin/CRATE_INTERFACE_STANDARD.md`
//!
//!
//! This crate provides in-memory job state management for the dual-call pattern:
//! 1. POST creates job, returns job_id + sse_url
//! 2. GET streams results via SSE
//!
//! # Modules
//!
//! - `error` - Job error types
//! - `state` - Job state enum
//! - `registry` - Job registry implementation
//! - `execution` - Job execution and streaming

// Module organization
mod error;
mod execution;
mod registry;
mod state;

// Re-exports
pub use error::JobError;
pub use execution::execute_and_stream;
pub use registry::{Job, JobRegistry, TokenReceiver, TokenSender};
pub use state::JobState;

// ============================================================================
// TESTS
// ============================================================================

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_create_job() {
        let registry: JobRegistry<String> = JobRegistry::new();
        let job_id = registry.create_job();

        assert!(job_id.starts_with("job-"));
        assert_eq!(registry.job_count(), 1);
    }

    #[test]
    fn test_get_job_state() {
        let registry: JobRegistry<String> = JobRegistry::new();
        let job_id = registry.create_job();

        let state = registry.get_job_state(&job_id).unwrap();
        assert!(matches!(state, JobState::Queued));
    }

    #[test]
    fn test_update_state() {
        let registry: JobRegistry<String> = JobRegistry::new();
        let job_id = registry.create_job();

        registry.update_state(&job_id, JobState::Running);

        let state = registry.get_job_state(&job_id).unwrap();
        assert!(matches!(state, JobState::Running));
    }

    #[tokio::test]
    async fn test_token_receiver() {
        let registry: JobRegistry<String> = JobRegistry::new();
        let job_id = registry.create_job();

        let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
        registry.set_token_receiver(&job_id, rx);

        // Send a token
        tx.send("test".to_string()).unwrap();

        // Take receiver and read token
        let mut receiver = registry.take_token_receiver(&job_id).unwrap();
        let received = receiver.recv().await.unwrap();
        assert_eq!(received, "test");
    }

    #[test]
    fn test_remove_job() {
        let registry: JobRegistry<String> = JobRegistry::new();
        let job_id = registry.create_job();

        assert_eq!(registry.job_count(), 1);

        let removed = registry.remove_job(&job_id);
        assert!(removed.is_some());
        assert_eq!(registry.job_count(), 0);
    }

    #[test]
    fn test_job_ids() {
        let registry: JobRegistry<String> = JobRegistry::new();
        let job_id1 = registry.create_job();
        let job_id2 = registry.create_job();

        let ids = registry.job_ids();
        assert_eq!(ids.len(), 2);
        assert!(ids.contains(&job_id1));
        assert!(ids.contains(&job_id2));
    }
}

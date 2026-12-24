use std::collections::HashMap;
use std::sync::Mutex;
use tokio::sync::mpsc::UnboundedReceiver;

/// The jobs of this worker, each with the receiver of its responses until a client takes it.
pub struct JobRegistry<T> {
    jobs: Mutex<HashMap<String, Option<UnboundedReceiver<T>>>>,
}

impl<T> JobRegistry<T> {
    #[must_use]
    pub fn new() -> Self {
        Self { jobs: Mutex::new(HashMap::new()) }
    }

    pub fn create_job(&self) -> String {
        let job_id = format!("job-{}", uuid::Uuid::new_v4());
        self.jobs.lock().unwrap().insert(job_id.clone(), None);
        job_id
    }

    /// Does nothing for a job that `create_job` did not make.
    pub fn set_token_receiver(&self, job_id: &str, receiver: UnboundedReceiver<T>) {
        if let Some(job) = self.jobs.lock().unwrap().get_mut(job_id) {
            *job = Some(receiver);
        }
    }

    pub fn take_token_receiver(&self, job_id: &str) -> Option<UnboundedReceiver<T>> {
        self.jobs.lock().unwrap().get_mut(job_id).and_then(Option::take)
    }
}

impl<T> Default for JobRegistry<T> {
    fn default() -> Self {
        Self::new()
    }
}

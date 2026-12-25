use crate::InferRequest;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum QueenRequest {
    /// Answered by a worker that the queen chooses, among those of the machine or with the id when these are given
    Infer {
        #[serde(flatten)]
        request: InferRequest,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        hive_id: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        worker_id: Option<String>,
    },
    /// Any other operation. The queen refuses it: those for models and workers are for the hive of a machine.
    #[serde(other)]
    Other,
}

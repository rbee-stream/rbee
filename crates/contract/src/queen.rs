use crate::{HiveOperation, InferRequest};
use serde::{de::Error, Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
pub enum QueenRequest {
    /// List the running workers.
    Status,
    Infer {
        #[serde(flatten)]
        request: InferRequest,
        #[serde(skip_serializing_if = "Option::is_none")]
        hive_id: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        worker_id: Option<String>,
    },
    /// An operation for one hive. A hive takes this same body and ignores the hive_id.
    #[serde(untagged)]
    Hive {
        hive_id: String,
        #[serde(flatten)]
        operation: HiveOperation,
    },
}

// Derived, an unknown operation or a missing field would only be "did not match any variant".
impl<'de> Deserialize<'de> for QueenRequest {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct Infer {
            #[serde(flatten)]
            request: InferRequest,
            hive_id: Option<String>,
            worker_id: Option<String>,
        }
        #[derive(Deserialize)]
        struct Target {
            hive_id: String,
        }

        let body = serde_json::Value::deserialize(deserializer)?;
        let request = match body["operation"].as_str() {
            Some("status") => Ok(Self::Status),
            Some("infer") => Infer::deserialize(&body)
                .map(|Infer { request, hive_id, worker_id }| Self::Infer { request, hive_id, worker_id }),
            _ => HiveOperation::deserialize(&body)
                .and_then(|operation| Ok(Self::Hive { hive_id: Target::deserialize(&body)?.hive_id, operation })),
        };
        request.map_err(D::Error::custom)
    }
}

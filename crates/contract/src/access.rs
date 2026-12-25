use crate::{ErrorCode, JobError};
use serde::{Deserialize, Serialize};

/// Body of the answer to a request that is refused
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct Refusal {
    pub error: RefusalCode,
    pub message: String,
}

impl Refusal {
    pub fn new(error: AccessCode, message: impl Into<String>) -> Self {
        Self { error: RefusalCode::Access(error), message: message.into() }
    }
}

impl From<JobError> for Refusal {
    fn from(JobError { code, message }: JobError) -> Self {
        Self { error: RefusalCode::Request(code), message }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
#[serde(untagged)]
pub enum RefusalCode {
    Request(ErrorCode),
    Access(AccessCode),
}

impl RefusalCode {
    pub const fn http_status(self) -> u16 {
        match self {
            Self::Request(code) => code.http_status(),
            Self::Access(AccessCode::OriginNotAllowed | AccessCode::HostNotAllowed) => 403,
            Self::Access(_) => 401,
        }
    }
}

/// Why a caller may not come in
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum AccessCode {
    /// A program, or the page of the daemon itself, did not send the secret
    TokenRequired,
    /// A website sent no token
    PairingRequired,
    /// The token is not valid any more
    InvalidToken,
    /// The pairing code is wrong or was used
    InvalidCode,
    /// The website is not on the list
    OriginNotAllowed,
    /// The daemon has no secret, and was called by a name that it does not know
    HostNotAllowed,
}

/// Body of `POST /v1/pair`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct PairRequest {
    /// Case, dashes and spaces do not matter.
    pub code: String,
}

/// Answer to `POST /v1/pair`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct Paired {
    pub token: String,
    /// "Bearer"
    pub token_type: String,
    /// Name of the machine
    pub hive_id: Option<String>,
}

/// Answer to `GET /v1/pair/code`
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "ts", derive(specta::Type))]
pub struct PairCode {
    pub code: String,
    /// How many browsers have a token
    pub paired_tokens: usize,
}

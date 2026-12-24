//! What this worker used from the shared rbee crates, copied so that those can change
//! while image work is parked. When images return, this folder is replaced by
//! rbee-contract and rbee-jobs.

pub mod addr;
pub mod device;
pub mod job_registry;
pub mod requests;

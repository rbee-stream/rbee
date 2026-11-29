// Hive WASM SDK - thin wrapper around job-client
// Pattern: Same as queen-rbee-sdk

#![warn(missing_docs)]

//! rbee-hive SDK - Rust SDK that compiles to WASM
//!
//! This crate provides JavaScript/TypeScript bindings to the rbee-hive system
//! by wrapping existing Rust crates (job-client, operations-contract, etc.)
//! and compiling to WASM.
//!
//! # Architecture
//!
//! ```text
//! job-client (existing) → rbee-hive-sdk (thin wrapper) → WASM → JavaScript
//! ```
//!
//! # Usage (JavaScript)
//!
//! ```javascript
//! import init, { HiveClient } from '@rbee/rbee-hive-sdk';
//!
//! await init();
//! const client = new HiveClient('http://localhost:7835');
//! await client.submitAndStream(operation, (line) => console.log(line));
//! ```

use wasm_bindgen::prelude::*;

// Modules (same structure as Queen SDK)
mod client;
mod conversions;
mod operations;
mod heartbeat; // Heartbeat monitoring

// Type exports for TypeScript generation
mod types;

// Re-export main client and operation builder
pub use client::HiveClient;
pub use operations::OperationBuilder;
pub use heartbeat::HeartbeatMonitor; // Heartbeat monitoring

// Re-export types from operations-contract (with TypeScript generation)
pub use operations_contract::ModelInfo;

// Re-export types from hive-contract (with TypeScript generation)
// hive-contract is a pure contract crate (types only, WASM-compatible)
pub use hive_contract::{HiveHeartbeatEvent, HiveInfo, ProcessStats};

/// Initialize the WASM module
///
/// This is called automatically when the WASM module is loaded
#[wasm_bindgen(start)]
pub fn init() {
    // Log to console so we know WASM loaded
    web_sys::console::log_1(&"🎉 [Hive SDK] WASM module initialized successfully!".into());
}

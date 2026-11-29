// Modular reorganization - API module
//! Public API for the narration system

pub mod emit;
pub mod macro_impl;

pub use emit::narrate; // Only export the modern API
pub use macro_impl::macro_emit;

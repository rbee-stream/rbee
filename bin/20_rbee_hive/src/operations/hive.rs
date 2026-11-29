//! Hive management operations
//!
//!
//! Handles:
//! - HiveCheck: Narration test through hive SSE

use anyhow::Result;
use observability_narration_core::n;
use operations_contract::Operation;

/// Handle hive-related operations
///
pub async fn handle_hive_operation(operation: &Operation) -> Result<()> {
    match operation {
        // HiveCheck - narration test through hive SSE
        // Narration context now set at router level, no need to set here
        Operation::HiveCheck { .. } => {
            n!("hive_check_start", "🔍 Starting hive narration check");
            crate::hive_check::handle_hive_check().await?;
            n!("hive_check_complete", "✅ Hive narration check complete");
            Ok(())
        }
        _ => Err(anyhow::anyhow!("Not a hive operation")),
    }
}

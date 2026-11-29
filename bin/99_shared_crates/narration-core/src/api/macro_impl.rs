// Phase 0 - Macro implementation
//! Internal implementation for the n!() macro

use crate::{mode::get_narration_mode, NarrationFields, NarrationLevel, NarrationMode};

/// Clean up closure names by removing `::{{closure}}` suffixes
///
/// Rust's function_name!() includes `::{{closure}}` for anonymous closures,
/// Clean closure name from function name
///
/// Removes `::{{closure}}` suffixes that appear in closure function names.
fn clean_closure_name(name: &str) -> String {
    // Remove all ::{{closure}} suffixes (can appear multiple times for nested closures)
    let mut cleaned = name.to_string();
    while cleaned.ends_with("::{{closure}}") {
        cleaned.truncate(cleaned.len() - "::{{closure}}".len());
    }
    cleaned
}

// ============================================================================
// ============================================================================
//
// This file previously had 6 wrapper functions all calling the same implementation:
//   1. macro_emit() → macro_emit_with_actor()
//   2. macro_emit_auto() → macro_emit_with_actor_and_level()
//   3. macro_emit_auto_with_level() → macro_emit_with_actor_and_level()
//   4. macro_emit_with_actor() → macro_emit_with_actor_and_level()
//   5. macro_emit_with_actor_and_level() → macro_emit_with_actor_fn_and_level()
//   6. macro_emit_auto_with_fn() → macro_emit_with_actor_fn_and_level()
//
// ❌ PROBLEM: This is a backwards compatibility pyramid creating permanent debt.
//    Every bug fix or feature needs to be tested through 6 different entry points.
//
// ✅ SOLUTION: Keep only the main implementation. The n!() macro calls it directly.
//    Breaking change: 0 minutes (nothing external uses these #[doc(hidden)] functions)
//    Maintenance saved: 6 functions → 1 function (83% reduction)
//
// See: .windsurf/rules/engineering-rules.md (RULE ZERO)
// ============================================================================

/// Emit narration from n!() macro (internal implementation)
///
/// This is called by n!() macro, not by users directly.
///
/// # Arguments
/// - `action`: Action name (e.g., "worker_spawn")
/// - `human`: Human-readable message (always required)
/// - `cute`: Optional cute message (if None, falls back to human)
/// - `story`: Optional story message (if None, falls back to human)
/// - `crate_name`: Crate name from env!("CARGO_CRATE_NAME")
/// - `fn_name`: Function name from stdext::function_name!()
#[doc(hidden)]
pub fn macro_emit(
    action: &'static str,
    human: &str,
    cute: Option<&str>,
    story: Option<&str>,
    crate_name: &'static str,
    fn_name: &'static str,
) {
    // Default to Info level (was a parameter in old function)
    let level = NarrationLevel::Info;
    let explicit_actor = Some(crate_name);
    let explicit_fn_name = Some(fn_name);
    // Get narration mode from global config
    let mode = get_narration_mode();

    // Select which message to display based on mode
    let selected_message = match mode {
        NarrationMode::Human => human,
        NarrationMode::Cute => cute.unwrap_or(human),
        NarrationMode::Story => story.unwrap_or(human),
    };

    // Get context if available (for job_id and correlation_id)
    // Phase 2 - Now also gets actor from context
    let ctx = crate::context::get_context();
    let job_id = ctx.as_ref().and_then(|c| c.job_id.clone());
    let correlation_id = ctx.as_ref().and_then(|c| c.correlation_id.clone());

    // Actor priority: explicit_actor > context > "unknown"
    let actor = explicit_actor.or_else(|| ctx.as_ref().and_then(|c| c.actor)).unwrap_or("unknown");

    // Function name priority: explicit_fn_name > thread-local > None
    // Thread-local is set by #[narrate_fn], explicit_fn_name is from function_name!()
    let fn_name = explicit_fn_name
        .map(|s| clean_closure_name(s))
        .or_else(|| crate::thread_actor::get_target().map(|s| clean_closure_name(&s)));

    // Target defaults to action
    let target = action.to_string();

    // Build fields with selected message
    // Include level and fn_name
    let fields = NarrationFields {
        actor,
        action,
        target,
        human: selected_message.to_string(),
        level, // Include level
        fn_name, // Function name from function_name!() or #[narrate_fn]
        cute: cute.map(|s| s.to_string()),
        story: story.map(|s| s.to_string()),
        job_id,
        correlation_id,
        ..Default::default()
    };

    // narrate() always uses Info level, ignoring fields.level!
    crate::narrate(fields, level);
}

//! Core TimeoutEnforcer struct and builder methods
//!
//! Created by:

use std::time::Duration;

/// Timeout enforcer with visual countdown feedback
///
///
/// # Example
/// ```no_run
/// use timeout_enforcer::TimeoutEnforcer;
/// use std::time::Duration;
///
/// async fn slow_operation() -> anyhow::Result<()> {
///     tokio::time::sleep(Duration::from_secs(5)).await;
///     Ok(())
/// }
///
/// #[tokio::main]
/// async fn main() -> anyhow::Result<()> {
///     TimeoutEnforcer::new(Duration::from_secs(10))
///         .with_label("Slow operation")
///         .enforce(slow_operation())
///         .await?;
///     Ok(())
/// }
/// ```
pub struct TimeoutEnforcer {
    pub(crate) duration: Duration,
    pub(crate) label: Option<String>,
    pub(crate) show_countdown: bool,
}

impl TimeoutEnforcer {
    /// Create a new timeout enforcer
    ///
    /// # Arguments
    /// * `duration` - Maximum time to wait before failing
    ///
    /// # Example
    /// ```
    /// use timeout_enforcer::TimeoutEnforcer;
    /// use std::time::Duration;
    ///
    /// let enforcer = TimeoutEnforcer::new(Duration::from_secs(30));
    /// ```
    pub fn new(duration: Duration) -> Self {
        // Countdown disabled by default to avoid interfering with other output
        Self { duration, label: None, show_countdown: false }
    }

    /// Set a label for the operation (shown in countdown)
    ///
    /// # Example
    /// ```
    /// use timeout_enforcer::TimeoutEnforcer;
    /// use std::time::Duration;
    ///
    /// let enforcer = TimeoutEnforcer::new(Duration::from_secs(30))
    ///     .with_label("Starting queen-rbee");
    /// ```
    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Enable countdown display (visual feedback)
    ///
    /// Note: Countdown is disabled by default to avoid interfering with other output.
    /// Only enable if you need the visual countdown feedback.
    ///
    /// # Example
    /// ```
    /// use timeout_enforcer::TimeoutEnforcer;
    /// use std::time::Duration;
    ///
    /// let enforcer = TimeoutEnforcer::new(Duration::from_secs(30))
    ///     .with_countdown();
    /// ```
    pub fn with_countdown(mut self) -> Self {
        self.show_countdown = true;
        self
    }

    /// Disable countdown display (silent mode)
    ///
    /// # Example
    /// ```
    /// use timeout_enforcer::TimeoutEnforcer;
    /// use std::time::Duration;
    ///
    /// let enforcer = TimeoutEnforcer::new(Duration::from_secs(30))
    ///     .silent();
    /// ```
    pub fn silent(mut self) -> Self {
        self.show_countdown = false;
        self
    }
}

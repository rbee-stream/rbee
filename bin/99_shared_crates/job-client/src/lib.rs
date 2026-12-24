//! Shared HTTP client for job submission and SSE streaming
//!
//! Consolidate job submission patterns
//!
//! This crate provides a reusable pattern for:
//! - Submitting operations to /v1/jobs endpoints
//! - Streaming SSE responses from /v1/jobs/{job_id}/stream
//! - Processing narration events
//!
//! # Usage
//!
//! ```rust,no_run
//! use job_client::JobClient;
//! use rbee_contract::QueenRequest;
//!
//! # async fn example() -> anyhow::Result<()> {
//! let client = JobClient::new("http://localhost:7833");
//!
//! let (_job_id, stream) = client.submit_and_stream(&QueenRequest::Status, |line| {
//!     println!("{}", line);
//!     Ok(())
//! }).await?;
//! stream.await?;
//! # Ok(())
//! # }
//! ```

use anyhow::Result;
use futures::stream::StreamExt;
use rbee_contract::JobAccepted;
use serde::Serialize;

const DONE: &str = "[DONE]";
const CANCELLED: &str = "[CANCELLED]";
const ERROR_PREFIX: &str = "[ERROR]";

// Helper for user-friendly error messages
fn make_connection_error(base_url: &str, operation_name: &str, err: reqwest::Error) -> anyhow::Error {
    let service_name = if base_url.contains("7835") { "rbee-hive" } else { "queen-rbee" };
    
    // Check error message for connection issues
    let err_msg = err.to_string();
    let is_connection_error = err_msg.contains("connection") || err_msg.contains("refused") || err_msg.contains("connect");
    let is_timeout = err.is_timeout();
    
    if is_connection_error {
        return anyhow::anyhow!(
            "Cannot connect to {} - is the service running?\n\n\
            Operation: {}\n\
            URL: {}\n\n\
            Troubleshooting:\n\
            • Check if the service is started\n\
            • Verify the port is correct\n\
            • Check firewall settings\n\n\
            Original error: {}",
            service_name,
            operation_name,
            base_url,
            err
        );
    }
    
    if is_timeout {
        return anyhow::anyhow!(
            "Request timed out connecting to {}\n\n\
            Operation: {}\n\
            URL: {}\n\n\
            The service may be overloaded or unresponsive.\n\n\
            Original error: {}",
            service_name,
            operation_name,
            base_url,
            err
        );
    }
    
    // Generic error with context
    anyhow::anyhow!(
        "Failed to connect to {}\n\n\
        Operation: {}\n\
        URL: {}\n\n\
        Error: {}",
        service_name,
        operation_name,
        base_url,
        err
    )
}

/// HTTP client for job submission and SSE streaming
///
/// Shared pattern used by:
/// - rbee-keeper → queen-rbee
/// - queen-rbee → rbee-hive
#[derive(Debug, Clone)]
pub struct JobClient {
    base_url: String,
    client: reqwest::Client,
    /// Sent as `Authorization: Bearer` when set (from `RBEE_TOKEN` by default)
    token: Option<String>,
}

impl JobClient {
    /// Create a new job client for the given base URL
    ///
    /// # Example
    /// ```
    /// use job_client::JobClient;
    ///
    /// let client = JobClient::new("http://localhost:8500");
    /// ```
    pub fn new(base_url: impl Into<String>) -> Self {
        Self::with_client(base_url, reqwest::Client::new())
    }

    /// Create a new job client with a custom reqwest client
    ///
    /// Useful for setting timeouts, custom headers, etc.
    pub fn with_client(base_url: impl Into<String>, client: reqwest::Client) -> Self {
        Self { base_url: base_url.into(), client, token: shared_token_from_env() }
    }

    /// Use `token` as the bearer token instead of `RBEE_TOKEN`
    pub fn with_token(mut self, token: Option<String>) -> Self {
        self.token = token;
        self
    }

    /// Attach the bearer token, if any
    fn authed(&self, request: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        match &self.token {
            Some(token) => request.bearer_auth(token),
            None => request,
        }
    }

    /// Submit a job and get job_id + streaming future
    ///
    /// Core pattern shared across rbee-keeper and queen-rbee
    ///
    /// # Breaking Change
    /// Previously returned `Result<String>` after streaming completed.
    /// Now returns `Result<(String, impl Future<Output = Result<()>>)>` immediately.
    ///
    /// This allows caller to:
    /// 1. Get job_id immediately (for cancellation)
    /// 2. Await the streaming future separately
    /// 3. Cancel via DELETE /v1/jobs/{job_id} before streaming completes
    ///
    /// # Arguments
    /// * `request` - The request to submit: a type of rbee-contract, tagged with `operation`
    /// * `line_handler` - Callback for each SSE line (without "data: " prefix)
    ///
    /// # Returns
    /// * `Ok((job_id, stream_future))` - Job ID and future that streams results
    ///
    /// # Errors
    ///
    /// Returns an error if submission fails. Streaming errors are returned from the future.
    ///
    /// # Example
    /// ```rust,no_run
    /// # use job_client::JobClient;
    /// # use rbee_contract::QueenRequest;
    /// # async fn example() -> anyhow::Result<()> {
    /// # let client = JobClient::new("http://localhost:7833");
    /// let (job_id, stream_fut) = client.submit_and_stream(&QueenRequest::Status, |line| {
    ///     println!("{}", line);
    ///     Ok(())
    /// }).await?;
    ///
    /// // Can now cancel with: DELETE /v1/jobs/{job_id}
    /// stream_fut.await?;
    /// # Ok(())
    /// # }
    /// ```
    pub async fn submit_and_stream<R, F>(
        &self,
        request: &R,
        line_handler: F,
    ) -> Result<(String, impl std::future::Future<Output = Result<()>> + use<'_, R, F>)>
    where
        R: Serialize,
        F: FnMut(&str) -> Result<()> + 'static + Send,
    {
        // 1. Serialize request to JSON
        let payload = serde_json::to_value(request)
            .map_err(|e| anyhow::anyhow!("Failed to serialize operation: {}", e))?;

        // 2. POST to /v1/jobs endpoint
        // Better error messages for connection failures
        let operation_name = payload["operation"].as_str().unwrap_or_default().to_string();
        let job_response: JobAccepted = self.authed(
            self.client
                .post(format!("{}/v1/jobs", self.base_url)),
            )
            .json(&payload)
            .send()
            .await
            .map_err(|e| make_connection_error(&self.base_url, &operation_name, e))?
            .json()
            .await
            .map_err(|e| anyhow::anyhow!("Failed to parse job response: {}", e))?;

        let job_id = job_response.job_id;

        // Return job_id immediately, stream in separate future
        // This allows caller to cancel before streaming completes
        let stream_future = self.stream_job_results(job_id.clone(), operation_name, line_handler);
        
        Ok((job_id, stream_future))
    }

    /// Stream job results (internal helper)
    ///
    async fn stream_job_results<F>(
        &self,
        job_id: String,
        operation_name: String,
        mut line_handler: F,
    ) -> Result<()>
    where
        F: FnMut(&str) -> Result<()>,
    {
        // 4. Connect to SSE stream
        // Better error messages for connection failures
        let stream_url = format!("{}/v1/jobs/{}/stream", self.base_url, job_id);
        let response = self.authed(
            self.client
                .get(&stream_url),
            )
            .send()
            .await
            .map_err(|e| make_connection_error(&self.base_url, &operation_name, e))?;

        if !response.status().is_success() {
            let error = response.text().await.unwrap_or_default();
            return Err(anyhow::anyhow!("SSE stream returned error: {}", error));
        }

        // 5. Stream bytes and process lines incrementally
        // Use bytes_stream() for proper streaming (no buffering)
        let mut stream = response.bytes_stream();
        let mut buffer = Vec::new();

        while let Some(chunk_result) = stream.next().await {
            let chunk = chunk_result.map_err(|e| anyhow::anyhow!("Stream error: {}", e))?;
            // Append to buffer
            buffer.extend_from_slice(&chunk);

            // Try to parse complete UTF-8 lines
            while let Some(newline_pos) = buffer.iter().position(|&b| b == b'\n') {
                // Extract line (including newline)
                let line_bytes = buffer.drain(..=newline_pos).collect::<Vec<_>>();

                // Convert to string (skip if invalid UTF-8)
                if let Ok(line) = std::str::from_utf8(&line_bytes) {
                    let line = line.trim();

                    // Strip "data:" or "data: " prefix if present (SSE format)
                    // Handle both "data:" (empty event) and "data: content"
                    let data = line
                        .strip_prefix("data: ")
                        .or_else(|| line.strip_prefix("data:"))
                        .unwrap_or(line);

                    // Skip empty lines (including bare "data:" events)
                    if data.is_empty() {
                        continue;
                    }

                    // Call handler for each line
                    line_handler(data)?;

                    if data == DONE {
                        return Ok(());
                    } else if data == CANCELLED {
                        return Err(anyhow::anyhow!("Job was cancelled"));
                    } else if let Some(error) = data.strip_prefix(ERROR_PREFIX) {
                        return Err(anyhow::anyhow!("Job failed: {}", error.trim_start()));
                    }
                }
            }
        }

        // Process any remaining data in buffer
        if !buffer.is_empty() {
            if let Ok(line) = std::str::from_utf8(&buffer) {
                let line = line.trim();
                let data = line.strip_prefix("data: ").unwrap_or(line);
                if !data.is_empty() {
                    line_handler(data)?;
                }
            }
        }

        // Return () not job_id (job_id already returned from submit_and_stream)
        Ok(())
    }

    /// Get the base URL
    pub fn base_url(&self) -> &str {
        &self.base_url
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_client_creation() {
        let client = JobClient::new("http://localhost:8500");
        assert_eq!(client.base_url(), "http://localhost:8500");
    }

    #[test]
    fn test_strip_data_prefix() {
        let line = "data: Hello world";
        let stripped = line.strip_prefix("data: ").unwrap_or(line);
        assert_eq!(stripped, "Hello world");
    }
}

/// `RBEE_TOKEN`, if set and non-empty
fn shared_token_from_env() -> Option<String> {
    std::env::var("RBEE_TOKEN").ok().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

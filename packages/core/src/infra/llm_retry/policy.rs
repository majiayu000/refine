pub const DEFAULT_MAX_RETRIES: usize = 3;
pub const DEFAULT_RETRY_BASE_DELAY_SECS: u64 = 10;
pub const DEFAULT_REQUEST_TIMEOUT_MILLIS: u64 = 90_000;

#[derive(Clone, Copy, Debug)]
pub struct LlmRetryPolicy {
    pub max_retries: usize,
    pub base_delay_secs: u64,
    pub request_timeout_millis: u64,
    /// Override the provider output limit and require a complete response.
    pub max_output_tokens: Option<u64>,
}

impl LlmRetryPolicy {
    pub fn new(max_retries: usize, base_delay_secs: u64, request_timeout_millis: u64) -> Self {
        Self {
            max_retries,
            base_delay_secs,
            request_timeout_millis,
            max_output_tokens: None,
        }
    }
}

impl Default for LlmRetryPolicy {
    fn default() -> Self {
        Self::new(
            DEFAULT_MAX_RETRIES,
            DEFAULT_RETRY_BASE_DELAY_SECS,
            DEFAULT_REQUEST_TIMEOUT_MILLIS,
        )
    }
}

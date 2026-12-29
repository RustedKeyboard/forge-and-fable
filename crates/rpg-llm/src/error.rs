use thiserror::Error;

use crate::types::UsageStats;

#[derive(Debug, Error, Clone, PartialEq)]
pub enum LlmError {
    #[error("generation cancelled by caller")]
    Cancelled {
        partial_narrative: String,
        usage: UsageStats,
    },

    #[error("HTTP transport error: {0}")]
    Http(String),

    #[error("LLM request timed out: {0}")]
    Timeout(String),

    #[error("provider returned HTTP {status}: {body}")]
    ApiStatus { status: u16, body: String },

    #[error("failed to parse provider stream: {0}")]
    StreamParse(String),

    #[error("invalid state JSON payload: {0}")]
    InvalidStateJson(String),

    #[error("LLM provider unavailable: {0}")]
    ProviderUnavailable(String),

    #[error("invalid provider configuration: {0}")]
    InvalidConfig(String),

    #[error("prompt construction error: {0}")]
    PromptError(String),
}

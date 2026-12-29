use std::path::PathBuf;

use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::LlmError;
use crate::provider::{LlmProvider, TokenSink};
use crate::types::{CancellationToken, CompletionRequest, CompletionResponse};

/// Configuration for the feature-gated in-process `llama.cpp` desktop runtime stub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalLlamaCppConfig {
    pub model_path: PathBuf,
    pub model_name: String,
    pub context_size: u32,
    pub gpu_layers: u32,
    pub threads: Option<u32>,
}

impl LocalLlamaCppConfig {
    pub fn new(model_path: impl Into<PathBuf>, model_name: impl Into<String>) -> Self {
        Self {
            model_path: model_path.into(),
            model_name: model_name.into(),
            context_size: 8192,
            gpu_layers: 0,
            threads: None,
        }
    }

    pub fn validate(&self) -> Result<(), LlmError> {
        if self.model_path.as_os_str().is_empty() {
            return Err(LlmError::InvalidConfig(
                "LocalLlamaCpp model_path cannot be empty".to_string(),
            ));
        }
        if self.model_name.trim().is_empty() {
            return Err(LlmError::InvalidConfig(
                "LocalLlamaCpp model_name cannot be empty".to_string(),
            ));
        }
        if self.context_size == 0 {
            return Err(LlmError::InvalidConfig(
                "LocalLlamaCpp context_size must be greater than zero".to_string(),
            ));
        }
        Ok(())
    }
}

/// Feature-gated (`local-llama`) stub for embedded GGUF inference via `llama.cpp`.
#[derive(Debug, Clone)]
pub struct LocalLlamaCpp {
    config: LocalLlamaCppConfig,
}

impl LocalLlamaCpp {
    pub fn new(config: LocalLlamaCppConfig) -> Result<Self, LlmError> {
        config.validate()?;
        Ok(Self { config })
    }

    pub fn config(&self) -> &LocalLlamaCppConfig {
        &self.config
    }
}

#[async_trait]
impl LlmProvider for LocalLlamaCpp {
    fn provider_id(&self) -> &str {
        "local_llama_cpp"
    }

    fn model_name(&self) -> &str {
        &self.config.model_name
    }

    async fn stream_completion(
        &self,
        _request: CompletionRequest,
        cancel: CancellationToken,
        _on_token: Option<TokenSink>,
    ) -> Result<CompletionResponse, LlmError> {
        if cancel.is_cancelled() {
            return Err(LlmError::Cancelled {
                partial_narrative: String::new(),
                usage: Default::default(),
            });
        }
        Err(LlmError::ProviderUnavailable(format!(
            "LocalLlamaCpp stub for '{}' ({}) is feature-gated; native llama.cpp bindings are not linked yet",
            self.config.model_name,
            self.config.model_path.display()
        )))
    }
}

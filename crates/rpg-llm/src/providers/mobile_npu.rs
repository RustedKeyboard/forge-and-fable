use async_trait::async_trait;
use serde::{Deserialize, Serialize};

use crate::error::LlmError;
use crate::provider::{LlmProvider, TokenSink};
use crate::types::{CancellationToken, CompletionRequest, CompletionResponse};

/// Target accelerator delegate for on-device mobile inference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MobileAccelerator {
    Auto,
    Metal,
    Vulkan,
    Nnapi,
    CpuFallback,
}

/// Configuration for the feature-gated (`mobile-npu`) native Android/iOS inference bridge stub.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MobileNpuConfig {
    pub model_id: String,
    pub accelerator: MobileAccelerator,
    pub max_context_tokens: u32,
}

impl MobileNpuConfig {
    pub fn new(model_id: impl Into<String>) -> Self {
        Self {
            model_id: model_id.into(),
            accelerator: MobileAccelerator::Auto,
            max_context_tokens: 4096,
        }
    }

    pub fn validate(&self) -> Result<(), LlmError> {
        if self.model_id.trim().is_empty() {
            return Err(LlmError::InvalidConfig(
                "MobileNpuBridge model_id cannot be empty".to_string(),
            ));
        }
        if self.max_context_tokens == 0 {
            return Err(LlmError::InvalidConfig(
                "MobileNpuBridge max_context_tokens must be greater than zero".to_string(),
            ));
        }
        Ok(())
    }
}

/// Feature-gated (`mobile-npu`) stub bridged to native Android/iOS inference plugins in Milestone 5.
#[derive(Debug, Clone)]
pub struct MobileNpuBridge {
    config: MobileNpuConfig,
}

impl MobileNpuBridge {
    pub fn new(config: MobileNpuConfig) -> Result<Self, LlmError> {
        config.validate()?;
        Ok(Self { config })
    }

    pub fn config(&self) -> &MobileNpuConfig {
        &self.config
    }
}

#[async_trait]
impl LlmProvider for MobileNpuBridge {
    fn provider_id(&self) -> &str {
        "mobile_npu"
    }

    fn model_name(&self) -> &str {
        &self.config.model_id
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
            "MobileNpuBridge stub for '{}' ({:?}) requires Milestone 5 native Android/iOS plugin bridge",
            self.config.model_id, self.config.accelerator
        )))
    }
}

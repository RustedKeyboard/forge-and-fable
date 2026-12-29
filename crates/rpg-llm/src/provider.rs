use std::sync::Arc;

use async_trait::async_trait;

use crate::error::LlmError;
use crate::types::{CancellationToken, CompletionRequest, CompletionResponse};

/// Callback invoked synchronously for each raw token chunk streamed by an `LlmProvider`.
pub type TokenSink = Arc<dyn Fn(&str) + Send + Sync>;

/// Object-safe LLM transport abstraction supporting streaming, cooperative cancellation,
/// and token/cost accounting across cloud, local, and mobile backends.
#[async_trait]
pub trait LlmProvider: Send + Sync {
    /// Stable provider identifier (e.g., `"openai_compatible"`, `"local_llama_cpp"`, `"mobile_npu"`).
    fn provider_id(&self) -> &str;

    /// Active model identifier configured on this provider.
    fn model_name(&self) -> &str;

    /// Streams a completion, invoking `on_token` with each delta chunk as it arrives.
    async fn stream_completion(
        &self,
        request: CompletionRequest,
        cancel: CancellationToken,
        on_token: Option<TokenSink>,
    ) -> Result<CompletionResponse, LlmError>;

    /// Executes a non-streaming completion (used for retry-once JSON repair and structured generators).
    async fn complete(
        &self,
        request: CompletionRequest,
        cancel: CancellationToken,
    ) -> Result<CompletionResponse, LlmError> {
        self.stream_completion(request, cancel, None).await
    }
}

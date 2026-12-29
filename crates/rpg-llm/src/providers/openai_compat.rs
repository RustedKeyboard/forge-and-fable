use std::time::Duration;

use async_trait::async_trait;
use futures_util::StreamExt;
use serde::{Deserialize, Serialize};

use crate::error::LlmError;
use crate::provider::{LlmProvider, TokenSink};
use crate::types::{
    CancellationToken, ChatMessage, CompletionRequest, CompletionResponse, PricingRates, UsageStats,
};

pub const DEFAULT_OPENAI_BASE_URL: &str = "https://api.openai.com/v1";
pub const DEFAULT_OLLAMA_BASE_URL: &str = "http://localhost:11434/v1";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OpenAiCompatibleConfig {
    pub base_url: String,
    pub api_key: Option<String>,
    pub model: String,
    pub timeout_secs: u64,
    pub pricing: Option<PricingRates>,
    pub include_usage_in_stream: bool,
    pub extra_headers: Vec<(String, String)>,
}

impl OpenAiCompatibleConfig {
    pub fn new(base_url: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            base_url: base_url.into(),
            api_key: None,
            model: model.into(),
            timeout_secs: 120,
            pricing: None,
            include_usage_in_stream: true,
            extra_headers: Vec::new(),
        }
    }

    pub fn openai(api_key: impl Into<String>, model: impl Into<String>) -> Self {
        Self {
            base_url: DEFAULT_OPENAI_BASE_URL.to_string(),
            api_key: Some(api_key.into()),
            model: model.into(),
            timeout_secs: 120,
            pricing: None,
            include_usage_in_stream: true,
            extra_headers: Vec::new(),
        }
    }

    /// Creates an API-key-free configuration targeting a local Ollama OpenAI-compatible server.
    pub fn ollama(model: impl Into<String>, base_url: Option<String>) -> Self {
        Self {
            base_url: base_url.unwrap_or_else(|| DEFAULT_OLLAMA_BASE_URL.to_string()),
            api_key: None,
            model: model.into(),
            timeout_secs: 180,
            pricing: None,
            include_usage_in_stream: true,
            extra_headers: Vec::new(),
        }
    }

    pub fn with_api_key(mut self, api_key: Option<String>) -> Self {
        self.api_key = api_key;
        self
    }

    pub fn with_pricing(mut self, pricing: PricingRates) -> Self {
        self.pricing = Some(pricing);
        self
    }

    pub fn with_timeout_secs(mut self, timeout_secs: u64) -> Self {
        self.timeout_secs = timeout_secs;
        self
    }

    pub fn validate(&self) -> Result<(), LlmError> {
        let base = self.base_url.trim();
        if base.is_empty() || (!base.starts_with("http://") && !base.starts_with("https://")) {
            return Err(LlmError::InvalidConfig(
                "base_url must start with http:// or https://".to_string(),
            ));
        }
        if self.model.trim().is_empty() {
            return Err(LlmError::InvalidConfig("model cannot be empty".to_string()));
        }
        if self.timeout_secs == 0 {
            return Err(LlmError::InvalidConfig(
                "timeout_secs must be greater than zero".to_string(),
            ));
        }
        Ok(())
    }
}

/// OpenAI-compatible chat completions provider supporting cloud APIs (OpenAI, OpenRouter,
/// Together, Groq, etc.) and local Ollama servers with SSE streaming and cancellation.
#[derive(Debug, Clone)]
pub struct OpenAiCompatible {
    config: OpenAiCompatibleConfig,
    client: reqwest::Client,
}

impl OpenAiCompatible {
    pub fn new(config: OpenAiCompatibleConfig) -> Result<Self, LlmError> {
        config.validate()?;
        let connect_secs = config.timeout_secs.clamp(5, 20);
        let mut builder = reqwest::Client::builder()
            .connect_timeout(Duration::from_secs(connect_secs))
            .timeout(Duration::from_secs(config.timeout_secs));
        let base_trimmed = config.base_url.trim();
        if base_trimmed.starts_with("http://127.0.0.1")
            || base_trimmed.starts_with("http://localhost")
            || base_trimmed.starts_with("http://[::1]")
        {
            builder = builder.no_proxy();
        }
        let client = builder
            .build()
            .map_err(|e| LlmError::Http(e.to_string()))?;
        Ok(Self { config, client })
    }

    pub fn config(&self) -> &OpenAiCompatibleConfig {
        &self.config
    }

    fn endpoint_url(&self) -> String {
        format!(
            "{}/chat/completions",
            self.config.base_url.trim_end_matches('/')
        )
    }

    fn build_http_request(&self, body: &ChatCompletionBody<'_>) -> reqwest::RequestBuilder {
        let mut req = self.client.post(self.endpoint_url()).json(body);
        if let Some(key) = self
            .config
            .api_key
            .as_deref()
            .map(str::trim)
            .filter(|k| !k.is_empty())
        {
            req = req.bearer_auth(key);
        }
        for (name, value) in &self.config.extra_headers {
            req = req.header(name.as_str(), value.as_str());
        }
        req
    }
}

#[derive(Serialize)]
struct ChatCompletionBody<'a> {
    model: &'a str,
    messages: &'a [ChatMessage],
    stream: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    stream_options: Option<StreamOptions>,
    #[serde(skip_serializing_if = "Option::is_none")]
    temperature: Option<f32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    max_tokens: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    response_format: Option<ResponseFormat>,
}

#[derive(Serialize)]
struct StreamOptions {
    include_usage: bool,
}

#[derive(Serialize)]
struct ResponseFormat {
    #[serde(rename = "type")]
    kind: &'static str,
}

#[derive(Deserialize)]
struct RawUsage {
    #[serde(default)]
    prompt_tokens: u32,
    #[serde(default)]
    completion_tokens: u32,
    #[serde(default)]
    total_tokens: Option<u32>,
}

#[derive(Deserialize)]
struct SseChunk {
    #[serde(default)]
    choices: Vec<SseChoice>,
    #[serde(default)]
    usage: Option<RawUsage>,
}

#[derive(Deserialize)]
struct SseChoice {
    #[serde(default)]
    delta: SseDelta,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Default, Deserialize)]
struct SseDelta {
    #[serde(default)]
    content: Option<String>,
}

#[derive(Deserialize)]
struct NonStreamResponse {
    #[serde(default)]
    choices: Vec<NonStreamChoice>,
    #[serde(default)]
    usage: Option<RawUsage>,
}

#[derive(Deserialize)]
struct NonStreamChoice {
    message: NonStreamMessage,
    #[serde(default)]
    finish_reason: Option<String>,
}

#[derive(Deserialize)]
struct NonStreamMessage {
    #[serde(default)]
    content: Option<String>,
}

enum SseLineOutcome {
    Continue,
    Done,
}

fn process_sse_line(
    line: &str,
    content: &mut String,
    finish_reason: &mut Option<String>,
    reported_usage: &mut Option<RawUsage>,
    on_token: Option<&TokenSink>,
) -> Result<SseLineOutcome, LlmError> {
    let trimmed = line.trim_end_matches('\r').trim();
    if trimmed.is_empty() || trimmed.starts_with(':') {
        return Ok(SseLineOutcome::Continue);
    }

    let Some(payload) = trimmed.strip_prefix("data:") else {
        return Ok(SseLineOutcome::Continue);
    };
    let data = payload.trim();
    if data.is_empty() {
        return Ok(SseLineOutcome::Continue);
    }
    if data == "[DONE]" {
        return Ok(SseLineOutcome::Done);
    }

    let chunk: SseChunk = serde_json::from_str(data)
        .map_err(|e| LlmError::StreamParse(format!("{e} (line: {data})")))?;

    if let Some(usage) = chunk.usage {
        *reported_usage = Some(usage);
    }

    if let Some(choice) = chunk.choices.into_iter().next() {
        if let Some(reason) = choice.finish_reason {
            *finish_reason = Some(reason);
        }
        if let Some(delta) = choice.delta.content {
            if !delta.is_empty() {
                content.push_str(&delta);
                if let Some(sink) = on_token {
                    sink(&delta);
                }
            }
        }
    }

    Ok(SseLineOutcome::Continue)
}

#[async_trait]
impl LlmProvider for OpenAiCompatible {
    fn provider_id(&self) -> &str {
        "openai_compatible"
    }

    fn model_name(&self) -> &str {
        &self.config.model
    }

    async fn stream_completion(
        &self,
        request: CompletionRequest,
        cancel: CancellationToken,
        on_token: Option<TokenSink>,
    ) -> Result<CompletionResponse, LlmError> {
        let prompt_tokens_est = request.estimate_prompt_tokens();

        if cancel.is_cancelled() {
            return Err(LlmError::Cancelled {
                partial_narrative: String::new(),
                usage: UsageStats::default(),
            });
        }

        let body = ChatCompletionBody {
            model: &self.config.model,
            messages: &request.messages,
            stream: true,
            stream_options: self
                .config
                .include_usage_in_stream
                .then_some(StreamOptions {
                    include_usage: true,
                }),
            temperature: request.temperature,
            max_tokens: request.max_tokens,
            response_format: request
                .json_mode
                .then_some(ResponseFormat { kind: "json_object" }),
        };

        let send_fut = self.build_http_request(&body).send();
        let response = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                return Err(LlmError::Cancelled {
                    partial_narrative: String::new(),
                    usage: UsageStats::default(),
                });
            }
            res = send_fut => res.map_err(|e| LlmError::Http(e.to_string()))?,
        };

        let status = response.status();
        if !status.is_success() {
            let err_body = tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    return Err(LlmError::Cancelled {
                        partial_narrative: String::new(),
                        usage: UsageStats::default(),
                    });
                }
                res = response.text() => res.unwrap_or_default(),
            };
            return Err(LlmError::ApiStatus {
                status: status.as_u16(),
                body: err_body,
            });
        }

        let mut byte_stream = response.bytes_stream();
        let mut line_buf: Vec<u8> = Vec::new();
        let mut content = String::new();
        let mut finish_reason: Option<String> = None;
        let mut reported_usage: Option<RawUsage> = None;
        let mut done = false;
        let chunk_idle_timeout = Duration::from_secs(self.config.timeout_secs.clamp(15, 60));

        while !done {
            let next_chunk = tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    let usage = UsageStats::estimated_from_text(
                        prompt_tokens_est,
                        &content,
                        self.config.pricing,
                    );
                    return Err(LlmError::Cancelled {
                        partial_narrative: content,
                        usage,
                    });
                }
                timed = tokio::time::timeout(chunk_idle_timeout, byte_stream.next()) => {
                    match timed {
                        Ok(item) => item,
                        Err(_) => {
                            return Err(LlmError::Timeout(format!(
                                "SSE stream stalled with no data for {}s",
                                chunk_idle_timeout.as_secs()
                            )));
                        }
                    }
                }
            };

            let Some(chunk_result) = next_chunk else {
                break;
            };
            let bytes = chunk_result.map_err(|e| LlmError::Http(e.to_string()))?;
            line_buf.extend_from_slice(&bytes);

            while let Some(nl_pos) = line_buf.iter().position(|&b| b == b'\n') {
                let raw_line: Vec<u8> = line_buf.drain(..=nl_pos).collect();
                let line_str = String::from_utf8_lossy(&raw_line[..raw_line.len() - 1]);
                if matches!(
                    process_sse_line(
                        &line_str,
                        &mut content,
                        &mut finish_reason,
                        &mut reported_usage,
                        on_token.as_ref(),
                    )?,
                    SseLineOutcome::Done
                ) {
                    done = true;
                    break;
                }
            }
        }

        if !done && !line_buf.is_empty() {
            let trailing = String::from_utf8_lossy(&line_buf);
            let _ = process_sse_line(
                &trailing,
                &mut content,
                &mut finish_reason,
                &mut reported_usage,
                on_token.as_ref(),
            )?;
        }

        let usage = match reported_usage {
            Some(raw) => UsageStats::from_counts(
                raw.prompt_tokens,
                raw.completion_tokens,
                raw.total_tokens,
                self.config.pricing,
                false,
            ),
            None => UsageStats::estimated_from_text(
                prompt_tokens_est,
                &content,
                self.config.pricing,
            ),
        };

        Ok(CompletionResponse {
            content,
            usage,
            finish_reason,
        })
    }

    async fn complete(
        &self,
        request: CompletionRequest,
        cancel: CancellationToken,
    ) -> Result<CompletionResponse, LlmError> {
        let prompt_tokens_est = request.estimate_prompt_tokens();

        if cancel.is_cancelled() {
            return Err(LlmError::Cancelled {
                partial_narrative: String::new(),
                usage: UsageStats::default(),
            });
        }

        let body = ChatCompletionBody {
            model: &self.config.model,
            messages: &request.messages,
            stream: false,
            stream_options: None,
            temperature: request.temperature,
            max_tokens: request.max_tokens,
            response_format: request
                .json_mode
                .then_some(ResponseFormat { kind: "json_object" }),
        };

        let send_fut = self.build_http_request(&body).send();
        let response = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                return Err(LlmError::Cancelled {
                    partial_narrative: String::new(),
                    usage: UsageStats::default(),
                });
            }
            res = send_fut => res.map_err(|e| LlmError::Http(e.to_string()))?,
        };

        let status = response.status();
        let text = tokio::select! {
            biased;
            _ = cancel.cancelled() => {
                return Err(LlmError::Cancelled {
                    partial_narrative: String::new(),
                    usage: UsageStats::default(),
                });
            }
            res = response.text() => res.map_err(|e| LlmError::Http(e.to_string()))?,
        };

        if !status.is_success() {
            return Err(LlmError::ApiStatus {
                status: status.as_u16(),
                body: text,
            });
        }

        let parsed: NonStreamResponse =
            serde_json::from_str(&text).map_err(|e| LlmError::StreamParse(e.to_string()))?;

        let (content, finish_reason) = parsed
            .choices
            .into_iter()
            .next()
            .map(|c| (c.message.content.unwrap_or_default(), c.finish_reason))
            .unwrap_or_default();

        let usage = match parsed.usage {
            Some(raw) => UsageStats::from_counts(
                raw.prompt_tokens,
                raw.completion_tokens,
                raw.total_tokens,
                self.config.pricing,
                false,
            ),
            None => UsageStats::estimated_from_text(
                prompt_tokens_est,
                &content,
                self.config.pricing,
            ),
        };

        Ok(CompletionResponse {
            content,
            usage,
            finish_reason,
        })
    }
}

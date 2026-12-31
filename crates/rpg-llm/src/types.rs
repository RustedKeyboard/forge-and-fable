use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use rpg_core::{estimate_tokens, AudioCue, SceneDescriptor};
use serde::{Deserialize, Serialize};
use tokio::sync::Notify;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChatRole {
    System,
    User,
    Assistant,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    pub role: ChatRole,
    pub content: String,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::System,
            content: content.into(),
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::User,
            content: content.into(),
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: ChatRole::Assistant,
            content: content.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompletionRequest {
    pub messages: Vec<ChatMessage>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    pub json_mode: bool,
}

impl CompletionRequest {
    pub fn new(messages: Vec<ChatMessage>) -> Self {
        Self {
            messages,
            temperature: Some(0.7),
            max_tokens: Some(1024),
            json_mode: false,
        }
    }

    pub fn with_temperature(mut self, temperature: f32) -> Self {
        self.temperature = Some(temperature);
        self
    }

    pub fn with_max_tokens(mut self, max_tokens: u32) -> Self {
        self.max_tokens = Some(max_tokens);
        self
    }

    pub fn with_json_mode(mut self, json_mode: bool) -> Self {
        self.json_mode = json_mode;
        self
    }

    pub fn estimate_prompt_tokens(&self) -> u32 {
        let total: usize = self
            .messages
            .iter()
            .map(|m| estimate_tokens(&m.content).saturating_add(4))
            .sum();
        total.min(u32::MAX as usize) as u32
    }
}

/// Optional per-million-token pricing used for the UI Token Budget & Est. Cost meter.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PricingRates {
    pub input_usd_per_million: f64,
    pub output_usd_per_million: f64,
}

impl PricingRates {
    pub const fn new(input_usd_per_million: f64, output_usd_per_million: f64) -> Self {
        Self {
            input_usd_per_million,
            output_usd_per_million,
        }
    }

    pub fn estimate_cost_usd(self, prompt_tokens: u32, completion_tokens: u32) -> f64 {
        let input_cost = (prompt_tokens as f64 / 1_000_000.0) * self.input_usd_per_million;
        let output_cost = (completion_tokens as f64 / 1_000_000.0) * self.output_usd_per_million;
        input_cost + output_cost
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct UsageStats {
    pub prompt_tokens: u32,
    pub completion_tokens: u32,
    pub total_tokens: u32,
    pub estimated_cost_usd: Option<f64>,
    pub usage_estimated: bool,
}

impl UsageStats {
    pub fn from_counts(
        prompt_tokens: u32,
        completion_tokens: u32,
        total_tokens: Option<u32>,
        pricing: Option<PricingRates>,
        usage_estimated: bool,
    ) -> Self {
        let total = total_tokens.unwrap_or_else(|| prompt_tokens.saturating_add(completion_tokens));
        let estimated_cost_usd =
            pricing.map(|rates| rates.estimate_cost_usd(prompt_tokens, completion_tokens));
        Self {
            prompt_tokens,
            completion_tokens,
            total_tokens: total,
            estimated_cost_usd,
            usage_estimated,
        }
    }

    pub fn estimated_from_text(
        prompt_tokens_est: u32,
        completion_text: &str,
        pricing: Option<PricingRates>,
    ) -> Self {
        let completion_tokens = estimate_tokens(completion_text).min(u32::MAX as usize) as u32;
        Self::from_counts(prompt_tokens_est, completion_tokens, None, pricing, true)
    }

    pub fn accumulate(&mut self, other: &UsageStats) {
        self.prompt_tokens = self.prompt_tokens.saturating_add(other.prompt_tokens);
        self.completion_tokens = self.completion_tokens.saturating_add(other.completion_tokens);
        self.total_tokens = self.total_tokens.saturating_add(other.total_tokens);
        self.usage_estimated = self.usage_estimated || other.usage_estimated;
        self.estimated_cost_usd = match (self.estimated_cost_usd, other.estimated_cost_usd) {
            (Some(a), Some(b)) => Some(a + b),
            (Some(a), None) => Some(a),
            (None, Some(b)) => Some(b),
            (None, None) => None,
        };
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CompletionResponse {
    pub content: String,
    pub usage: UsageStats,
    pub finish_reason: Option<String>,
}

/// Lightweight, cloneable cooperative cancellation token for aborting active LLM streams.
#[derive(Debug, Clone, Default)]
pub struct CancellationToken {
    cancelled: Arc<AtomicBool>,
    notify: Arc<Notify>,
}

impl CancellationToken {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn cancel(&self) {
        if !self.cancelled.swap(true, Ordering::SeqCst) {
            self.notify.notify_waiters();
        }
    }

    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    pub async fn cancelled(&self) {
        if self.is_cancelled() {
            return;
        }
        let notified = self.notify.notified();
        // Re-check after registering the waiter to avoid missed wakeups.
        if self.is_cancelled() {
            return;
        }
        notified.await;
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingRoll {
    pub stat: String,
    pub dc: u8,
    pub reason: String,
}

fn default_empty_args() -> serde_json::Value {
    serde_json::json!({})
}

/// Tool call requested by the LLM narrator.
///
/// The Rust rules engine validates and executes these requests; the LLM never
/// mutates HP, AC, gold, inventory, or conditions directly.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmToolCall {
    pub tool: String,
    #[serde(default = "default_empty_args")]
    pub args: serde_json::Value,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodexUpdateKind {
    Npc,
    Location,
    Quest,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CodexUpdateProposal {
    pub kind: CodexUpdateKind,
    pub name: String,
    pub note: String,
}

fn default_audio_cue() -> AudioCue {
    AudioCue::None
}

/// Structured Part 2 JSON contract emitted after `---STATE_JSON---`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TurnStatePayload {
    pub scene: SceneDescriptor,
    #[serde(default)]
    pub pending_roll: Option<PendingRoll>,
    #[serde(default)]
    pub quick_actions: Vec<String>,
    #[serde(default)]
    pub tool_calls: Vec<LlmToolCall>,
    #[serde(default)]
    pub codex_updates: Vec<CodexUpdateProposal>,
    #[serde(default = "default_audio_cue")]
    pub audio_cue: AudioCue,
    #[serde(default)]
    pub image_prompt: Option<String>,
}

impl TurnStatePayload {
    /// Safe non-mutating fallback used when both initial parse and retry-once JSON repair fail.
    pub fn fallback_from_scene(current_scene: SceneDescriptor) -> Self {
        Self {
            scene: current_scene,
            pending_roll: None,
            quick_actions: vec![
                "Look around carefully".to_string(),
                "Press onward".to_string(),
            ],
            tool_calls: Vec::new(),
            codex_updates: Vec::new(),
            audio_cue: AudioCue::None,
            image_prompt: None,
        }
    }
}

/// User/system preference for selecting an on-device `llama.cpp` inference accelerator.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalAcceleratorPreference {
    /// Automatically prefer NPU (e.g., Qualcomm Hexagon HTP / OpenVINO NPU),
    /// then GPU (Vulkan / OpenCL / Metal / CUDA), then CPU fallback.
    #[default]
    Auto,
    /// Prefer an NPU / dedicated AI accelerator (falls back gracefully if unavailable).
    Npu,
    /// Prefer GPU offload (Vulkan / OpenCL / Metal / CUDA; falls back to CPU if unavailable).
    Gpu,
    /// Force 100% CPU execution (`n_gpu_layers = 0`).
    Cpu,
}

/// Normalized hardware category for a `ggml` runtime backend device.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeDeviceKind {
    Npu,
    Gpu,
    IntegratedGpu,
    Accelerator,
    Cpu,
    Unknown,
}

impl RuntimeDeviceKind {
    pub const fn is_npu_tier(self) -> bool {
        matches!(self, Self::Npu | Self::Accelerator)
    }

    pub const fn is_gpu_tier(self) -> bool {
        matches!(self, Self::Gpu | Self::IntegratedGpu)
    }
}

/// Live `ggml` backend device discovered by `llama.cpp` at runtime.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RuntimeBackendDevice {
    pub index: usize,
    pub name: String,
    pub description: String,
    pub backend: String,
    pub device_kind: RuntimeDeviceKind,
    pub memory_total_mb: u64,
    pub memory_free_mb: u64,
}

/// Verification snapshot of the actual backend used to load the current local GGUF model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActiveLocalBackendStatus {
    pub model_name: String,
    pub device_index: Option<usize>,
    pub device_name: String,
    pub backend: String,
    pub device_kind: RuntimeDeviceKind,
    pub offloaded_layers: u32,
    pub is_using_npu: bool,
    pub is_using_gpu: bool,
    pub fallback_reason: Option<String>,
}

/// Complete runtime verification report for the compiled-in `llama.cpp` backend.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalRuntimeProbe {
    pub local_llama_compiled: bool,
    pub compiled_backends: Vec<String>,
    pub supports_gpu_offload: bool,
    pub npu_available: bool,
    pub gpu_available: bool,
    pub devices: Vec<RuntimeBackendDevice>,
    pub recommended_device_name: Option<String>,
    pub recommended_backend: String,
    pub active_backend: Option<ActiveLocalBackendStatus>,
    pub diagnostic_note: String,
}

impl LocalRuntimeProbe {
    pub fn unavailable(reason: impl Into<String>) -> Self {
        Self {
            local_llama_compiled: false,
            compiled_backends: Vec::new(),
            supports_gpu_offload: false,
            npu_available: false,
            gpu_available: false,
            devices: Vec::new(),
            recommended_device_name: None,
            recommended_backend: "unavailable".to_string(),
            active_backend: None,
            diagnostic_note: reason.into(),
        }
    }
}

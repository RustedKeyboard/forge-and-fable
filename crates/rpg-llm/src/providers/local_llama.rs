use std::num::NonZeroU32;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::{LlamaChatMessage, LlamaChatTemplate, LlamaModel};
use llama_cpp_2::sampling::LlamaSampler;
use serde::{Deserialize, Serialize};

use crate::error::LlmError;
use crate::provider::{LlmProvider, TokenSink};
use crate::types::{
    CancellationToken, ChatMessage, ChatRole, CompletionRequest, CompletionResponse, UsageStats,
};

/// Configuration for the feature-gated in-process `llama.cpp` GGUF runtime.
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
        let default_ctx = if cfg!(any(target_os = "android", target_os = "ios")) {
            4096
        } else {
            8192
        };
        Self {
            model_path: model_path.into(),
            model_name: model_name.into(),
            context_size: default_ctx,
            gpu_layers: 0,
            threads: None,
        }
    }

    pub fn with_context_size(mut self, context_size: u32) -> Self {
        self.context_size = context_size;
        self
    }

    pub fn with_gpu_layers(mut self, gpu_layers: u32) -> Self {
        self.gpu_layers = gpu_layers;
        self
    }

    pub fn with_threads(mut self, threads: Option<u32>) -> Self {
        self.threads = threads;
        self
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

#[derive(Debug, Clone, PartialEq, Eq)]
struct ModelCacheKey {
    model_path: PathBuf,
    gpu_layers: u32,
}

struct CachedLlamaModel {
    key: ModelCacheKey,
    model: Arc<LlamaModel>,
}

static LLAMA_BACKEND: OnceLock<Result<LlamaBackend, String>> = OnceLock::new();
static MODEL_CACHE: OnceLock<Mutex<Option<CachedLlamaModel>>> = OnceLock::new();
static INFERENCE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn global_backend() -> Result<&'static LlamaBackend, LlmError> {
    let res = LLAMA_BACKEND.get_or_init(|| {
        let mut backend =
            LlamaBackend::init().map_err(|e| format!("failed to initialize llama.cpp backend: {e}"))?;
        backend.void_logs();
        Ok(backend)
    });
    match res {
        Ok(backend) => Ok(backend),
        Err(msg) => Err(LlmError::ProviderUnavailable(msg.clone())),
    }
}

fn model_cache() -> &'static Mutex<Option<CachedLlamaModel>> {
    MODEL_CACHE.get_or_init(|| Mutex::new(None))
}

fn inference_lock() -> &'static Mutex<()> {
    INFERENCE_LOCK.get_or_init(|| Mutex::new(()))
}

/// Releases any memory-mapped GGUF model currently cached in process memory.
/// Call this before deleting a model file or switching away from local inference.
pub fn clear_cached_local_model() {
    if let Ok(mut guard) = model_cache().lock() {
        *guard = None;
    }
}

fn load_or_get_cached_model(
    backend: &LlamaBackend,
    model_path: &Path,
    gpu_layers: u32,
) -> Result<Arc<LlamaModel>, LlmError> {
    if !model_path.exists() {
        return Err(LlmError::ProviderUnavailable(format!(
            "local GGUF model file not found at '{}'",
            model_path.display()
        )));
    }

    let key = ModelCacheKey {
        model_path: model_path.to_path_buf(),
        gpu_layers,
    };

    {
        let guard = model_cache().lock().map_err(|_| {
            LlmError::ProviderUnavailable("local llama model cache lock poisoned".into())
        })?;
        if let Some(ref cached) = *guard {
            if cached.key == key {
                return Ok(Arc::clone(&cached.model));
            }
        }
    }

    // Evict any previously loaded model BEFORE loading the new one to avoid
    // doubling peak RAM usage on mobile devices.
    {
        let mut guard = model_cache().lock().map_err(|_| {
            LlmError::ProviderUnavailable("local llama model cache lock poisoned".into())
        })?;
        *guard = None;
    }

    let params = LlamaModelParams::default()
        .with_n_gpu_layers(gpu_layers)
        .with_use_mmap(true)
        .with_use_mlock(false);

    let model = LlamaModel::load_from_file(backend, model_path, &params).map_err(|e| {
        LlmError::ProviderUnavailable(format!(
            "failed to load local GGUF model '{}': {e}",
            model_path.display()
        ))
    })?;
    let model = Arc::new(model);

    {
        let mut guard = model_cache().lock().map_err(|_| {
            LlmError::ProviderUnavailable("local llama model cache lock poisoned".into())
        })?;
        *guard = Some(CachedLlamaModel {
            key,
            model: Arc::clone(&model),
        });
    }

    Ok(model)
}

fn resolve_thread_counts(configured: Option<u32>) -> (i32, i32) {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(4);
    let gen_threads = configured.unwrap_or_else(|| {
        if cfg!(any(target_os = "android", target_os = "ios")) {
            // Prefer performance/big cores on mobile big.LITTLE SoCs to avoid
            // efficiency-core stalls and thermal throttling.
            (cores / 2).clamp(2, 6)
        } else {
            (cores / 2).clamp(2, 8)
        }
    });
    let batch_threads = configured.unwrap_or_else(|| {
        if cfg!(any(target_os = "android", target_os = "ios")) {
            (cores / 2).clamp(2, 6)
        } else {
            cores.clamp(2, 12)
        }
    });
    (gen_threads.max(1) as i32, batch_threads.max(1) as i32)
}

/// Formats messages using Gemma 4's native `<|turn>role\n...<turn|>` control tags
/// with thinking disabled (`<|channel>thought\n<channel|>`) for responsive RPG turns.
pub(crate) fn format_gemma4_prompt(messages: &[ChatMessage]) -> String {
    let mut out = String::new();
    for msg in messages {
        let role = match msg.role {
            ChatRole::System => "system",
            ChatRole::User => "user",
            ChatRole::Assistant => "model",
        };
        out.push_str("<|turn>");
        out.push_str(role);
        out.push('\n');
        out.push_str(msg.content.trim());
        out.push_str("<turn|>\n");
    }
    out.push_str("<|turn>model\n<|channel>thought\n<channel|>");
    out
}

fn format_chatml_prompt(messages: &[ChatMessage], suppress_think: bool) -> String {
    let mut out = String::new();
    for msg in messages {
        let role = match msg.role {
            ChatRole::System => "system",
            ChatRole::User => "user",
            ChatRole::Assistant => "assistant",
        };
        out.push_str("<|im_start|>");
        out.push_str(role);
        out.push('\n');
        out.push_str(&msg.content);
        out.push_str("<|im_end|>\n");
    }
    out.push_str("<|im_start|>assistant\n");
    if suppress_think {
        out.push_str("<think>\n\n</think>\n\n");
    }
    out
}

fn format_prompt_for_model(
    model: &LlamaModel,
    messages: &[ChatMessage],
) -> Result<String, LlmError> {
    let arch = model
        .meta_val_str("general.architecture")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let embedded_tmpl = model.chat_template(None).ok();
    let embedded_str = embedded_tmpl
        .as_ref()
        .and_then(|t| t.to_str().ok())
        .unwrap_or("");

    // Gemma 4 uses `<|turn>role\n...<turn|>` which is not recognized by the heuristic
    // C `llama_chat_apply_template` fallback table (only Gemma 2/3 `<start_of_turn>` is).
    if arch.starts_with("gemma4") || embedded_str.contains("<|turn>") {
        return Ok(format_gemma4_prompt(messages));
    }

    let llama_messages: Vec<LlamaChatMessage> = messages
        .iter()
        .map(|m| {
            let role = match m.role {
                ChatRole::System => "system",
                ChatRole::User => "user",
                ChatRole::Assistant => "assistant",
            };
            // Sanitize any NUL bytes before converting to CString.
            let clean = m.content.replace('\0', "");
            LlamaChatMessage::new(role.to_string(), clean)
        })
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| LlmError::PromptError(format!("failed to construct llama chat message: {e}")))?;

    if let Some(ref tmpl) = embedded_tmpl {
        if let Ok(mut rendered) = model.apply_chat_template(tmpl, &llama_messages, true) {
            // For Qwen 3 / Qwen 3.5 thinking-capable ChatML models, seed an empty
            // `<think>` block so on-device RPG turns stream narrative immediately.
            if embedded_str.contains("enable_thinking")
                && embedded_str.contains("<think>")
                && !rendered.contains("<think>")
            {
                rendered.push_str("<think>\n\n</think>\n\n");
            }
            return Ok(rendered);
        }
    }

    // Fallback to ChatML via llama.cpp or manual formatting.
    if let Ok(chatml) = LlamaChatTemplate::new("chatml") {
        if let Ok(rendered) = model.apply_chat_template(&chatml, &llama_messages, true) {
            return Ok(rendered);
        }
    }

    Ok(format_chatml_prompt(messages, false))
}

fn sampling_seed() -> u32 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.subsec_nanos() ^ (d.as_secs() as u32))
        .unwrap_or(1337);
    if nanos == 0 {
        1337
    } else {
        nanos
    }
}

fn build_sampler(model: &LlamaModel, temperature: f32, json_mode: bool) -> LlamaSampler {
    if temperature <= 0.01 || (json_mode && temperature <= 0.05) {
        return LlamaSampler::greedy();
    }
    LlamaSampler::chain_simple([
        LlamaSampler::penalties(model.n_vocab(), 64, 1.08, 0.0, 0.0),
        LlamaSampler::top_k(40),
        LlamaSampler::top_p(0.92, 1),
        LlamaSampler::min_p(0.05, 1),
        LlamaSampler::temp(temperature),
        LlamaSampler::dist(sampling_seed()),
    ])
}

fn run_blocking_inference(
    config: &LocalLlamaCppConfig,
    request: &CompletionRequest,
    cancel: &CancellationToken,
    on_token: Option<&TokenSink>,
) -> Result<CompletionResponse, LlmError> {
    if cancel.is_cancelled() {
        return Err(LlmError::Cancelled {
            partial_narrative: String::new(),
            usage: UsageStats::default(),
        });
    }

    let _serial = inference_lock().lock().map_err(|_| {
        LlmError::ProviderUnavailable("local llama inference lock poisoned".into())
    })?;

    if cancel.is_cancelled() {
        return Err(LlmError::Cancelled {
            partial_narrative: String::new(),
            usage: UsageStats::default(),
        });
    }

    let backend = global_backend()?;
    let model = load_or_get_cached_model(backend, &config.model_path, config.gpu_layers)?;

    if cancel.is_cancelled() {
        return Err(LlmError::Cancelled {
            partial_narrative: String::new(),
            usage: UsageStats::default(),
        });
    }

    let prompt = format_prompt_for_model(&model, &request.messages)?;
    let vocab = model.vocab();

    // Avoid duplicating BOS if the rendered prompt already carries an explicit BOS marker.
    let add_special = !prompt.starts_with("<bos>")
        && !prompt.starts_with("<|begin_of_text|>")
        && !prompt.starts_with("<s>");
    let prompt_tokens = vocab.tokenize(prompt.as_bytes(), add_special, true);
    if prompt_tokens.is_empty() {
        return Err(LlmError::PromptError(
            "formatted local LLM prompt tokenized to zero tokens".into(),
        ));
    }

    let requested_max_tokens = request.max_tokens.unwrap_or(1024).max(32);
    let n_ctx_train = model.n_ctx_train().max(512);
    let max_allowed_ctx = if cfg!(any(target_os = "android", target_os = "ios")) {
        n_ctx_train.min(8192)
    } else {
        n_ctx_train.min(16384)
    };

    let min_needed_ctx = (prompt_tokens.len() as u32)
        .saturating_add(requested_max_tokens.min(1024))
        .saturating_add(64);
    let effective_ctx = config
        .context_size
        .max(min_needed_ctx)
        .min(max_allowed_ctx)
        .max(512);

    if prompt_tokens.len() >= effective_ctx as usize {
        return Err(LlmError::PromptError(format!(
            "prompt length ({} tokens) exceeds local model context window ({effective_ctx} tokens); reduce Hot Window Turns in Settings",
            prompt_tokens.len()
        )));
    }

    let n_batch = 512u32.min(effective_ctx);
    let (n_threads, n_threads_batch) = resolve_thread_counts(config.threads);

    let ctx_params = LlamaContextParams::default()
        .with_n_ctx(NonZeroU32::new(effective_ctx))
        .with_n_batch(n_batch)
        .with_n_ubatch(n_batch)
        .with_n_threads(n_threads)
        .with_n_threads_batch(n_threads_batch);

    let mut ctx = model.new_context(backend, ctx_params).map_err(|e| {
        LlmError::ProviderUnavailable(format!(
            "failed to allocate llama.cpp context (n_ctx={effective_ctx}): {e}"
        ))
    })?;

    // Prefill prompt tokens in `n_batch`-sized chunks so long RPG prompts never overflow batch capacity.
    let mut batch = LlamaBatch::new(n_batch as usize, 1);
    let last_prompt_idx = prompt_tokens.len() - 1;
    let prompt_token_count = prompt_tokens.len() as u32;

    for (chunk_idx, chunk) in prompt_tokens.chunks(n_batch as usize).enumerate() {
        if cancel.is_cancelled() {
            return Err(LlmError::Cancelled {
                partial_narrative: String::new(),
                usage: UsageStats::from_counts(prompt_token_count, 0, None, None, false),
            });
        }
        batch.clear();
        let base_pos = chunk_idx * (n_batch as usize);
        for (offset, &tok) in chunk.iter().enumerate() {
            let pos = base_pos + offset;
            batch
                .add(tok, pos as i32, &[0], pos == last_prompt_idx)
                .map_err(|e| LlmError::ProviderUnavailable(format!("llama batch add failed: {e}")))?;
        }
        ctx.decode(&mut batch).map_err(|e| {
            LlmError::ProviderUnavailable(format!("llama prompt prefill decode failed: {e}"))
        })?;
    }

    let temperature = request.temperature.unwrap_or(0.7);
    let mut sampler = build_sampler(&model, temperature, request.json_mode);

    let available_gen_slots = effective_ctx.saturating_sub(prompt_token_count);
    let max_gen_tokens = requested_max_tokens.min(available_gen_slots);

    let mut decoder = encoding_rs::UTF_8.new_decoder();
    let mut piece_bytes: Vec<u8> = Vec::with_capacity(64);
    let mut piece_str = String::with_capacity(64);
    let mut full_output = String::with_capacity(1024);
    let mut generated_tokens: u32 = 0;
    let mut finish_reason = Some("length".to_string());
    let mut cur_pos = prompt_tokens.len() as i32;

    while generated_tokens < max_gen_tokens {
        if cancel.is_cancelled() {
            return Err(LlmError::Cancelled {
                partial_narrative: full_output,
                usage: UsageStats::from_counts(
                    prompt_token_count,
                    generated_tokens,
                    None,
                    None,
                    false,
                ),
            });
        }

        let token = sampler.sample(&ctx, batch.n_tokens() - 1);
        if vocab.is_eog(token) {
            finish_reason = Some("stop".to_string());
            break;
        }

        generated_tokens = generated_tokens.saturating_add(1);

        piece_bytes.clear();
        piece_str.clear();
        vocab.token_to_piece_into(token, &mut piece_bytes, false, None);
        if !piece_bytes.is_empty() {
            if let Some(max_len) = decoder.max_utf8_buffer_length(piece_bytes.len()) {
                piece_str.reserve(max_len);
                let _ = decoder.decode_to_string(&piece_bytes, &mut piece_str, false);
                if !piece_str.is_empty() {
                    full_output.push_str(&piece_str);
                    if let Some(sink) = on_token {
                        sink(&piece_str);
                    }
                }
            }
        }

        // Prepare next single-token decode step unless we just hit the max token cap.
        if generated_tokens >= max_gen_tokens {
            break;
        }

        batch.clear();
        batch
            .add(token, cur_pos, &[0], true)
            .map_err(|e| LlmError::ProviderUnavailable(format!("llama batch add failed: {e}")))?;
        cur_pos += 1;

        ctx.decode(&mut batch).map_err(|e| {
            LlmError::ProviderUnavailable(format!("llama token decode failed: {e}"))
        })?;
    }

    // Flush any remaining buffered UTF-8 bytes from the streaming decoder.
    piece_str.clear();
    if let Some(max_len) = decoder.max_utf8_buffer_length(0) {
        piece_str.reserve(max_len);
        let _ = decoder.decode_to_string(&[], &mut piece_str, true);
        if !piece_str.is_empty() {
            full_output.push_str(&piece_str);
            if let Some(sink) = on_token {
                sink(&piece_str);
            }
        }
    }

    Ok(CompletionResponse {
        content: full_output,
        usage: UsageStats::from_counts(prompt_token_count, generated_tokens, None, None, false),
        finish_reason,
    })
}

/// Feature-gated (`local-llama`) embedded GGUF inference provider powered by `llama.cpp`.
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
        request: CompletionRequest,
        cancel: CancellationToken,
        on_token: Option<TokenSink>,
    ) -> Result<CompletionResponse, LlmError> {
        if cancel.is_cancelled() {
            return Err(LlmError::Cancelled {
                partial_narrative: String::new(),
                usage: UsageStats::default(),
            });
        }

        let config = self.config.clone();
        tokio::task::spawn_blocking(move || {
            run_blocking_inference(&config, &request, &cancel, on_token.as_ref())
        })
        .await
        .map_err(|e| {
            LlmError::ProviderUnavailable(format!("local llama.cpp worker task failed: {e}"))
        })?
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gemma4_prompt_formats_system_user_and_disables_thinking() {
        let msgs = vec![
            ChatMessage::system("You are a Dungeon Master."),
            ChatMessage::user("I open the rusted gate."),
        ];
        let prompt = format_gemma4_prompt(&msgs);
        assert_eq!(
            prompt,
            "<|turn>system\nYou are a Dungeon Master.<turn|>\n<|turn>user\nI open the rusted gate.<turn|>\n<|turn>model\n<|channel>thought\n<channel|>"
        );
    }
}

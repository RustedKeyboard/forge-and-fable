use std::num::NonZeroU32;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, TryLockError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use async_trait::async_trait;
use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::{LlamaModelParams, LlamaSplitMode};
use llama_cpp_2::model::{LlamaChatMessage, LlamaChatTemplate, LlamaModel};
use llama_cpp_2::sampling::LlamaSampler;
use llama_cpp_2::token::logit_bias::LlamaLogitBias;
use llama_cpp_2::{list_llama_ggml_backend_devices, LlamaBackendDevice, LlamaBackendDeviceType};
use serde::{Deserialize, Serialize};

use crate::error::LlmError;
use crate::provider::{LlmProvider, TokenSink};
use crate::stream_parser::find_state_json_start;
use crate::types::{
    ActiveLocalBackendStatus, CancellationToken, ChatMessage, ChatRole, CompletionRequest,
    CompletionResponse, LocalAcceleratorPreference, LocalRuntimeProbe, RuntimeBackendDevice,
    RuntimeDeviceKind, UsageStats,
};

const DEFAULT_LOCAL_TIMEOUT_SECS: u64 = 180;
/// Default layer count offloaded when an NPU or GPU backend is detected (`llama.cpp` clamps to
/// total model layers, so `999` cleanly offloads all layers).
pub const DEFAULT_AUTO_OFFLOAD_LAYERS: u32 = 999;
/// Hard ceiling on tokens spent inside an unexpected thought block before force-closing it.
const MAX_LOCAL_THOUGHT_TOKENS: u32 = 96;

/// Special/control token texts that unconditionally end a model turn even if a GGUF
/// failed to mark them as EOG in vocabulary metadata.
const TURN_STOP_CONTROL_TOKENS: &[&str] = &[
    "<turn|>",
    "<|turn>",
    "<|im_end|>",
    "<|im_start|>",
    "<|eot_id|>",
    "<end_of_turn>",
    "<|end|>",
    "<|endoftext|>",
    "</s>",
];

/// Thought-boundary control tokens that must be preserved during token decoding so our
/// thought guard & `DelimitedStreamParser` can suppress reasoning cleanly instead of
/// dropping the tags and exposing raw thought text.
const THOUGHT_BOUNDARY_TOKENS: &[&str] = &[
    "<think>",
    "</think>",
    "<|think|>",
    "<|thought|>",
    "<|/thought|>",
    "<|channel>",
    "<channel|>",
];

/// Opening thought tokens to suppress via logit bias (`-inf`) so thinking-capable local
/// models (Qwen 3 / Qwen 3.5 / Gemma 4 / DeepSeek-R1) immediately emit narrative prose.
const THINK_OPEN_BAN_CANDIDATES: &[&str] = &[
    "<think>",
    "<|think|>",
    "<|thought|>",
    "<|channel>",
];

fn default_timeout_secs() -> u64 {
    DEFAULT_LOCAL_TIMEOUT_SECS
}

/// Configuration for the feature-gated in-process `llama.cpp` GGUF runtime.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalLlamaCppConfig {
    pub model_path: PathBuf,
    pub model_name: String,
    pub context_size: u32,
    /// `None` = automatically offload all layers when an NPU or GPU backend is available,
    /// or `0` on CPU-only builds. `Some(0)` forces CPU-only execution.
    #[serde(default)]
    pub gpu_layers: Option<u32>,
    #[serde(default)]
    pub accelerator_preference: LocalAcceleratorPreference,
    pub threads: Option<u32>,
    #[serde(default = "default_timeout_secs")]
    pub timeout_secs: u64,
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
            gpu_layers: None,
            accelerator_preference: LocalAcceleratorPreference::Auto,
            threads: None,
            timeout_secs: DEFAULT_LOCAL_TIMEOUT_SECS,
        }
    }

    pub fn with_context_size(mut self, context_size: u32) -> Self {
        self.context_size = context_size;
        self
    }

    pub fn with_gpu_layers(mut self, gpu_layers: u32) -> Self {
        self.gpu_layers = Some(gpu_layers);
        self
    }

    pub fn with_gpu_layers_opt(mut self, gpu_layers: Option<u32>) -> Self {
        self.gpu_layers = gpu_layers;
        self
    }

    pub fn with_accelerator_preference(
        mut self,
        preference: LocalAcceleratorPreference,
    ) -> Self {
        self.accelerator_preference = preference;
        self
    }

    pub fn with_threads(mut self, threads: Option<u32>) -> Self {
        self.threads = threads;
        self
    }

    pub fn with_timeout_secs(mut self, timeout_secs: u64) -> Self {
        self.timeout_secs = timeout_secs.max(10);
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
        if self.timeout_secs == 0 {
            return Err(LlmError::InvalidConfig(
                "LocalLlamaCpp timeout_secs must be greater than zero".to_string(),
            ));
        }
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ModelCacheKey {
    model_path: PathBuf,
    gpu_layers: Option<u32>,
    accelerator_preference: LocalAcceleratorPreference,
}

struct CachedLlamaModel {
    key: ModelCacheKey,
    model: Arc<LlamaModel>,
    active_status: ActiveLocalBackendStatus,
}

static LLAMA_BACKEND: OnceLock<Result<LlamaBackend, String>> = OnceLock::new();
static MODEL_CACHE: OnceLock<Mutex<Option<CachedLlamaModel>>> = OnceLock::new();
static INFERENCE_LOCK: OnceLock<Mutex<()>> = OnceLock::new();
static LAST_ACTIVE_BACKEND: OnceLock<Mutex<Option<ActiveLocalBackendStatus>>> = OnceLock::new();

fn last_active_backend_cell() -> &'static Mutex<Option<ActiveLocalBackendStatus>> {
    LAST_ACTIVE_BACKEND.get_or_init(|| Mutex::new(None))
}

fn record_active_backend(status: ActiveLocalBackendStatus) {
    if let Ok(mut guard) = last_active_backend_cell().lock() {
        *guard = Some(status);
    }
}

/// Returns the verified backend status of the most recently loaded local GGUF model, if any.
pub fn last_active_local_backend() -> Option<ActiveLocalBackendStatus> {
    last_active_backend_cell()
        .lock()
        .ok()
        .and_then(|g| g.clone())
}

/// Classifies a `ggml` device into NPU, GPU, IntegratedGpu, Accelerator, CPU, or Unknown.
/// Note: `ggml-hexagon` (Qualcomm Snapdragon HTP NPU) reports `GGML_BACKEND_DEVICE_TYPE_GPU`
/// upstream in llama.cpp, so we detect Hexagon/HTP/QNN/OpenVINO-NPU/NNAPI by name & backend.
pub(crate) fn classify_backend_device(
    backend: &str,
    name: &str,
    description: &str,
    raw_type: LlamaBackendDeviceType,
) -> RuntimeDeviceKind {
    let combined = format!("{backend} {name} {description}").to_ascii_lowercase();
    let is_npu_signature = combined.contains("hexagon")
        || combined.contains("htp")
        || combined.contains("qnn")
        || combined.contains("npu")
        || combined.contains("nnapi")
        || combined.contains("cdsp")
        || combined.contains("ethos")
        || combined.contains("ane");

    if is_npu_signature {
        return RuntimeDeviceKind::Npu;
    }

    match raw_type {
        LlamaBackendDeviceType::Cpu => RuntimeDeviceKind::Cpu,
        LlamaBackendDeviceType::Accelerator => RuntimeDeviceKind::Accelerator,
        LlamaBackendDeviceType::Gpu => RuntimeDeviceKind::Gpu,
        LlamaBackendDeviceType::IntegratedGpu => RuntimeDeviceKind::IntegratedGpu,
        LlamaBackendDeviceType::Unknown => RuntimeDeviceKind::Unknown,
    }
}

fn convert_backend_device(dev: LlamaBackendDevice) -> RuntimeBackendDevice {
    let device_kind =
        classify_backend_device(&dev.backend, &dev.name, &dev.description, dev.device_type);
    RuntimeBackendDevice {
        index: dev.index,
        name: dev.name,
        description: dev.description,
        backend: dev.backend,
        device_kind,
        memory_total_mb: (dev.memory_total / (1024 * 1024)) as u64,
        memory_free_mb: (dev.memory_free / (1024 * 1024)) as u64,
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ExecutionAttempt {
    pub device_index: Option<usize>,
    pub device_name: String,
    pub backend: String,
    pub device_kind: RuntimeDeviceKind,
    pub gpu_layers: u32,
    pub fallback_reason: Option<String>,
}

/// Builds an ordered execution plan (`primary -> fallback -> cpu`) from the user's
/// preference, optional layer override, and enumerated `ggml` runtime devices.
pub(crate) fn resolve_execution_attempts(
    preference: LocalAcceleratorPreference,
    requested_gpu_layers: Option<u32>,
    devices: &[RuntimeBackendDevice],
) -> Vec<ExecutionAttempt> {
    let cpu_device = devices
        .iter()
        .find(|d| d.device_kind == RuntimeDeviceKind::Cpu);
    let cpu_attempt = |reason: Option<String>| ExecutionAttempt {
        device_index: None,
        device_name: cpu_device
            .map(|d| d.name.clone())
            .unwrap_or_else(|| "CPU".to_string()),
        backend: cpu_device
            .map(|d| d.backend.clone())
            .unwrap_or_else(|| "CPU".to_string()),
        device_kind: RuntimeDeviceKind::Cpu,
        gpu_layers: 0,
        fallback_reason: reason,
    };

    if preference == LocalAcceleratorPreference::Cpu {
        return vec![cpu_attempt(Some(
            "CPU-only mode selected in Settings".to_string(),
        ))];
    }
    if requested_gpu_layers == Some(0) {
        return vec![cpu_attempt(Some(
            "Offload layers explicitly set to 0".to_string(),
        ))];
    }

    let offload_layers = requested_gpu_layers.unwrap_or(DEFAULT_AUTO_OFFLOAD_LAYERS);
    let npu_dev = devices.iter().find(|d| d.device_kind.is_npu_tier());
    let gpu_dev = devices.iter().find(|d| d.device_kind.is_gpu_tier());

    let to_attempt = |dev: &RuntimeBackendDevice, reason: Option<String>| ExecutionAttempt {
        device_index: Some(dev.index),
        device_name: if dev.description.trim().is_empty() {
            dev.name.clone()
        } else {
            format!("{} ({})", dev.name, dev.description.trim())
        },
        backend: dev.backend.clone(),
        device_kind: dev.device_kind,
        gpu_layers: offload_layers,
        fallback_reason: reason,
    };

    let mut attempts = Vec::new();
    match preference {
        LocalAcceleratorPreference::Auto => {
            if let Some(npu) = npu_dev {
                attempts.push(to_attempt(npu, None));
            }
            if let Some(gpu) = gpu_dev {
                attempts.push(to_attempt(gpu, None));
            }
            let cpu_reason = if attempts.is_empty() {
                Some(
                    "No NPU or GPU ggml backend is active in this binary; running on CPU"
                        .to_string(),
                )
            } else {
                None
            };
            attempts.push(cpu_attempt(cpu_reason));
        }
        LocalAcceleratorPreference::Npu => {
            if let Some(npu) = npu_dev {
                attempts.push(to_attempt(npu, None));
                if let Some(gpu) = gpu_dev {
                    attempts.push(to_attempt(
                        gpu,
                        Some("NPU model load failed; fell back to GPU".to_string()),
                    ));
                }
                attempts.push(cpu_attempt(Some(
                    "NPU offload failed; fell back to CPU".to_string(),
                )));
            } else if let Some(gpu) = gpu_dev {
                attempts.push(to_attempt(
                    gpu,
                    Some(format!(
                        "No NPU ggml backend detected in this binary; fell back to GPU ({})",
                        gpu.backend
                    )),
                ));
                attempts.push(cpu_attempt(Some(
                    "No NPU backend detected and GPU load failed; fell back to CPU".to_string(),
                )));
            } else {
                attempts.push(cpu_attempt(Some(
                    "NPU requested, but this binary has no Hexagon/NPU or GPU ggml backend compiled in; running on CPU"
                        .to_string(),
                )));
            }
        }
        LocalAcceleratorPreference::Gpu => {
            if let Some(gpu) = gpu_dev {
                attempts.push(to_attempt(gpu, None));
                attempts.push(cpu_attempt(Some(
                    "GPU model load failed; fell back to CPU".to_string(),
                )));
            } else {
                attempts.push(cpu_attempt(Some(
                    "GPU requested, but no Vulkan/OpenCL/Metal/CUDA ggml backend is compiled in; running on CPU"
                        .to_string(),
                )));
            }
        }
        LocalAcceleratorPreference::Cpu => unreachable!(),
    }

    attempts
}

/// Probes the live `llama.cpp` runtime for compiled-in & active NPU/GPU/CPU `ggml` devices.
pub fn probe_local_llama_runtime() -> LocalRuntimeProbe {
    let backend = match global_backend() {
        Ok(b) => b,
        Err(err) => return LocalRuntimeProbe::unavailable(err.to_string()),
    };

    let devices: Vec<RuntimeBackendDevice> = list_llama_ggml_backend_devices()
        .into_iter()
        .map(convert_backend_device)
        .collect();

    let mut compiled_backends = Vec::new();
    for dev in &devices {
        if !dev.backend.trim().is_empty() && !compiled_backends.contains(&dev.backend) {
            compiled_backends.push(dev.backend.clone());
        }
    }

    let supports_gpu_offload = backend.supports_gpu_offload();
    let npu_dev = devices.iter().find(|d| d.device_kind.is_npu_tier());
    let gpu_dev = devices.iter().find(|d| d.device_kind.is_gpu_tier());
    let npu_available = npu_dev.is_some();
    let gpu_available = gpu_dev.is_some();

    let (recommended_device_name, recommended_backend, diagnostic_note) = if let Some(npu) = npu_dev
    {
        (
            Some(if npu.description.trim().is_empty() {
                npu.name.clone()
            } else {
                format!("{} ({})", npu.name, npu.description.trim())
            }),
            npu.backend.clone(),
            format!(
                "NPU acceleration ready via {} ({}). Auto mode will offload GGUF layers to NPU first.",
                npu.backend, npu.name
            ),
        )
    } else if let Some(gpu) = gpu_dev {
        (
            Some(if gpu.description.trim().is_empty() {
                gpu.name.clone()
            } else {
                format!("{} ({})", gpu.name, gpu.description.trim())
            }),
            gpu.backend.clone(),
            format!(
                "GPU acceleration ready via {} ({}). No NPU ggml backend (e.g. Hexagon HTP) is active in this build.",
                gpu.backend, gpu.name
            ),
        )
    } else {
        (
            devices
                .iter()
                .find(|d| d.device_kind == RuntimeDeviceKind::Cpu)
                .map(|d| d.name.clone()),
            "CPU".to_string(),
            if cfg!(target_os = "android") {
                "Running CPU-only llama.cpp (0 layers offloaded). Rebuild Android with scripts/build-android-npu.ps1 (GGML_HEXAGON=ON for Qualcomm Snapdragon NPU and/or --features local-llama-vulkan for Adreno/Mali GPU)."
                    .to_string()
            } else {
                "Running CPU-only llama.cpp (0 layers offloaded). Rebuild with --features local-llama-vulkan / local-llama-cuda / local-llama-metal or GGML_OPENVINO=ON to enable hardware offload."
                    .to_string()
            },
        )
    };

    LocalRuntimeProbe {
        local_llama_compiled: true,
        compiled_backends,
        supports_gpu_offload,
        npu_available,
        gpu_available,
        devices,
        recommended_device_name,
        recommended_backend,
        active_backend: last_active_local_backend(),
        diagnostic_note,
    }
}

fn global_backend() -> Result<&'static LlamaBackend, LlmError> {
    let res = LLAMA_BACKEND.get_or_init(|| {
        let mut backend = LlamaBackend::init()
            .map_err(|e| format!("failed to initialize llama.cpp backend: {e}"))?;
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

/// Acquires the global local inference mutex while staying responsive to cancellation and
/// wall-clock timeouts so queued calls never hang indefinitely behind a slow turn.
fn acquire_inference_lock_cancellable(
    cancel: &CancellationToken,
    deadline: Instant,
    timeout_secs: u64,
) -> Result<MutexGuard<'static, ()>, LlmError> {
    loop {
        if cancel.is_cancelled() {
            return Err(LlmError::Cancelled {
                partial_narrative: String::new(),
                usage: UsageStats::default(),
            });
        }
        if Instant::now() >= deadline {
            return Err(LlmError::Timeout(format!(
                "timed out after {timeout_secs}s waiting for active local inference to finish"
            )));
        }
        match inference_lock().try_lock() {
            Ok(guard) => return Ok(guard),
            Err(TryLockError::WouldBlock) => std::thread::sleep(Duration::from_millis(25)),
            Err(TryLockError::Poisoned(_)) => {
                return Err(LlmError::ProviderUnavailable(
                    "local llama inference lock poisoned".into(),
                ));
            }
        }
    }
}

/// Releases any memory-mapped GGUF model currently cached in process memory.
/// Call this before deleting a model file or switching away from local inference.
pub fn clear_cached_local_model() {
    if let Ok(mut guard) = model_cache().lock() {
        *guard = None;
    }
    if let Ok(mut guard) = last_active_backend_cell().lock() {
        *guard = None;
    }
}

/// Returns `true` when a local GGUF model is currently resident in `MODEL_CACHE`.
pub fn is_local_model_resident() -> bool {
    model_cache()
        .lock()
        .map(|guard| guard.is_some())
        .unwrap_or(false)
}

/// Loads (or reuses) the configured local GGUF model onto the preferred accelerator (`HTP0` / GPU / CPU)
/// so the compute arbiter can restore the Dungeon Master LLM asynchronously after art inference frees memory.
pub fn preload_local_model(
    config: &LocalLlamaCppConfig,
    cancel: &CancellationToken,
) -> Result<ActiveLocalBackendStatus, LlmError> {
    config.validate()?;
    if cancel.is_cancelled() {
        return Err(LlmError::Cancelled {
            partial_narrative: String::new(),
            usage: UsageStats::default(),
        });
    }

    let timeout_secs = config.timeout_secs.max(10);
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);
    let _serial = acquire_inference_lock_cancellable(cancel, deadline, timeout_secs)?;

    if cancel.is_cancelled() {
        return Err(LlmError::Cancelled {
            partial_narrative: String::new(),
            usage: UsageStats::default(),
        });
    }

    let backend = global_backend()?;
    let _model = load_or_get_cached_model(backend, config)?;
    last_active_local_backend().ok_or_else(|| {
        LlmError::ProviderUnavailable("local model loaded without active backend status".into())
    })
}

fn load_or_get_cached_model(
    backend: &LlamaBackend,
    config: &LocalLlamaCppConfig,
) -> Result<Arc<LlamaModel>, LlmError> {
    let model_path = &config.model_path;
    if !model_path.exists() {
        return Err(LlmError::ProviderUnavailable(format!(
            "local GGUF model file not found at '{}'",
            model_path.display()
        )));
    }

    let key = ModelCacheKey {
        model_path: model_path.to_path_buf(),
        gpu_layers: config.gpu_layers,
        accelerator_preference: config.accelerator_preference,
    };

    {
        let guard = model_cache().lock().map_err(|_| {
            LlmError::ProviderUnavailable("local llama model cache lock poisoned".into())
        })?;
        if let Some(ref cached) = *guard {
            if cached.key == key {
                record_active_backend(cached.active_status.clone());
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

    let devices: Vec<RuntimeBackendDevice> = list_llama_ggml_backend_devices()
        .into_iter()
        .map(convert_backend_device)
        .collect();
    let attempts =
        resolve_execution_attempts(config.accelerator_preference, config.gpu_layers, &devices);

    let mut prior_failure: Option<String> = None;
    let mut loaded_pair: Option<(LlamaModel, ActiveLocalBackendStatus)> = None;

    for attempt in attempts {
        let mut params = LlamaModelParams::default()
            .with_n_gpu_layers(attempt.gpu_layers)
            .with_use_mmap(true)
            .with_use_mlock(false);

        if let Some(dev_idx) = attempt.device_index {
            params = params.with_split_mode(LlamaSplitMode::None);
            match params.with_devices(&[dev_idx]) {
                Ok(p) => params = p,
                Err(e) => {
                    prior_failure = Some(format!(
                        "failed to select {} device #{dev_idx}: {e}",
                        attempt.backend
                    ));
                    continue;
                }
            }
        }

        match LlamaModel::load_from_file(backend, model_path, &params) {
            Ok(model) => {
                let effective_layers = if attempt.gpu_layers > 0 {
                    attempt.gpu_layers.min(model.n_layer())
                } else {
                    0
                };
                let is_using_npu =
                    effective_layers > 0 && attempt.device_kind.is_npu_tier();
                let is_using_gpu =
                    effective_layers > 0 && attempt.device_kind.is_gpu_tier();
                let fallback_reason = match (prior_failure.take(), attempt.fallback_reason) {
                    (Some(err), Some(note)) => Some(format!("{note} ({err})")),
                    (Some(err), None) => Some(err),
                    (None, note) => note,
                };
                let status = ActiveLocalBackendStatus {
                    model_name: config.model_name.clone(),
                    device_index: attempt.device_index,
                    device_name: attempt.device_name,
                    backend: attempt.backend,
                    device_kind: attempt.device_kind,
                    offloaded_layers: effective_layers,
                    is_using_npu,
                    is_using_gpu,
                    fallback_reason,
                };
                loaded_pair = Some((model, status));
                break;
            }
            Err(e) => {
                prior_failure = Some(format!(
                    "{} ({}) load failed: {e}",
                    attempt.backend, attempt.device_name
                ));
            }
        }
    }

    let (model, active_status) = loaded_pair.ok_or_else(|| {
        LlmError::ProviderUnavailable(format!(
            "failed to load local GGUF model '{}': {}",
            model_path.display(),
            prior_failure.unwrap_or_else(|| "no viable backend attempts".to_string())
        ))
    })?;

    record_active_backend(active_status.clone());
    let model = Arc::new(model);

    {
        let mut guard = model_cache().lock().map_err(|_| {
            LlmError::ProviderUnavailable("local llama model cache lock poisoned".into())
        })?;
        *guard = Some(CachedLlamaModel {
            key,
            model: Arc::clone(&model),
            active_status,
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

pub(crate) fn append_empty_think_block_if_needed(rendered: &mut String, should_suppress: bool) {
    if should_suppress
        && !rendered.ends_with("<think>\n\n</think>\n\n")
        && !rendered.ends_with("<think>\n</think>\n\n")
        && !rendered.ends_with("<think></think>\n")
    {
        rendered.push_str("<think>\n\n</think>\n\n");
    }
}

fn format_prompt_for_model(
    model: &LlamaModel,
    model_name: &str,
    messages: &[ChatMessage],
) -> Result<String, LlmError> {
    let arch = model
        .meta_val_str("general.architecture")
        .unwrap_or_default()
        .to_ascii_lowercase();
    let model_name_lower = model_name.to_ascii_lowercase();
    let embedded_tmpl = model.chat_template(None).ok();
    let embedded_str = embedded_tmpl
        .as_ref()
        .and_then(|t| t.to_str().ok())
        .unwrap_or("");

    // Gemma 4 uses `<|turn>role\n...<turn|>` which is not recognized by the heuristic
    // C `llama_chat_apply_template` fallback table (only Gemma 2/3 `<start_of_turn>` is).
    if arch.starts_with("gemma4")
        || embedded_str.contains("<|turn>")
        || model_name_lower.contains("gemma4")
        || model_name_lower.contains("gemma-4")
    {
        return Ok(format_gemma4_prompt(messages));
    }

    let supports_think_tags = embedded_str.contains("<think>")
        || embedded_str.contains("enable_thinking")
        || arch.starts_with("qwen3")
        || model_name_lower.contains("qwen3")
        || model_name_lower.contains("qwen_3")
        || model_name_lower.contains("deepseek-r1")
        || model_name_lower.contains("deepseek_r1");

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
            append_empty_think_block_if_needed(&mut rendered, supports_think_tags);
            return Ok(rendered);
        }
    }

    // Fallback to ChatML via llama.cpp or manual formatting.
    if let Ok(chatml) = LlamaChatTemplate::new("chatml") {
        if let Ok(mut rendered) = model.apply_chat_template(&chatml, &llama_messages, true) {
            append_empty_think_block_if_needed(&mut rendered, supports_think_tags);
            return Ok(rendered);
        }
    }

    Ok(format_chatml_prompt(messages, supports_think_tags))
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

/// Finds single-token thinking-open special/control tokens in the model's vocabulary so
/// the sampler can ban them with `-inf` logit bias and keep RPG turns fast and thought-free.
fn collect_think_suppression_biases(model: &LlamaModel) -> Vec<LlamaLogitBias> {
    let vocab = model.vocab();
    let mut biases: Vec<LlamaLogitBias> = Vec::new();

    for &tag in THINK_OPEN_BAN_CANDIDATES {
        let toks = vocab.tokenize(tag.as_bytes(), false, true);
        if toks.len() == 1 {
            let tok = toks[0];
            let exact_match = vocab
                .text(tok)
                .and_then(|c| c.to_str().ok())
                .map(|s| s == tag)
                .unwrap_or(false);
            if (exact_match || vocab.is_control(tok))
                && !biases.iter().any(|b| b.token() == tok)
            {
                biases.push(LlamaLogitBias::new(tok, f32::NEG_INFINITY));
            }
        }
    }

    biases
}

fn build_sampler(model: &LlamaModel, temperature: f32, json_mode: bool) -> LlamaSampler {
    let think_biases = collect_think_suppression_biases(model);

    if temperature <= 0.01 || (json_mode && temperature <= 0.05) {
        if think_biases.is_empty() {
            return LlamaSampler::greedy();
        }
        return LlamaSampler::chain_simple([
            LlamaSampler::logit_bias(model.n_vocab(), &think_biases),
            LlamaSampler::greedy(),
        ]);
    }

    let mut chain: Vec<LlamaSampler> = Vec::with_capacity(7);
    if !think_biases.is_empty() {
        chain.push(LlamaSampler::logit_bias(model.n_vocab(), &think_biases));
    }
    chain.push(LlamaSampler::penalties(
        model.n_vocab(),
        64,
        1.08,
        0.0,
        0.0,
    ));
    chain.push(LlamaSampler::top_k(40));
    chain.push(LlamaSampler::top_p(0.92, 1));
    chain.push(LlamaSampler::min_p(0.05, 1));
    chain.push(LlamaSampler::temp(temperature));
    chain.push(LlamaSampler::dist(sampling_seed()));
    LlamaSampler::chain_simple(chain)
}

/// Lightweight tracker that detects when a model finishes its top-level JSON object
/// (either in `json_mode` or after `---STATE_JSON---` on a normal RPG turn) so local
/// CPU inference stops immediately instead of wasting minutes generating trailing text.
#[derive(Debug, Default)]
pub(crate) struct JsonCompletionTracker {
    active: bool,
    started: bool,
    in_string: bool,
    escaped: bool,
    depth: usize,
    pending_delim: String,
    at_line_start: bool,
    in_thought_close: Option<&'static str>,
    thought_scan_tail: String,
    thought_tokens: u32,
}

impl JsonCompletionTracker {
    pub(crate) fn new(json_mode: bool) -> Self {
        Self {
            active: json_mode,
            at_line_start: true,
            ..Self::default()
        }
    }

    /// Feeds one decoded token piece. Returns `(json_complete, force_close_tag)` where
    /// `force_close_tag` is `Some("</think>\n\n")` or `Some("<channel|>\n")` if the model
    /// got stuck inside a runaway thought block past `MAX_LOCAL_THOUGHT_TOKENS`.
    pub(crate) fn observe_piece(&mut self, piece: &str) -> (bool, Option<&'static str>) {
        if piece.is_empty() {
            return (false, None);
        }

        // Track thought open/close boundaries so braces or delimiters inside thoughts
        // never falsely trigger early JSON completion.
        self.thought_scan_tail.push_str(piece);
        if self.thought_scan_tail.len() > 64 {
            let mut cut = self.thought_scan_tail.len() - 64;
            while !self.thought_scan_tail.is_char_boundary(cut) {
                cut += 1;
            }
            self.thought_scan_tail.drain(..cut);
        }
        let lower_tail = self.thought_scan_tail.to_ascii_lowercase();

        if let Some(close_tag) = self.in_thought_close {
            if lower_tail.contains(close_tag) {
                self.in_thought_close = None;
                self.thought_tokens = 0;
                self.thought_scan_tail.clear();
                self.at_line_start = true;
            } else {
                self.thought_tokens = self.thought_tokens.saturating_add(1);
                if self.thought_tokens >= MAX_LOCAL_THOUGHT_TOKENS {
                    let forced = if close_tag == "<channel|>" {
                        "<channel|>\n"
                    } else {
                        "</think>\n\n"
                    };
                    self.in_thought_close = None;
                    self.thought_tokens = 0;
                    self.thought_scan_tail.clear();
                    self.at_line_start = true;
                    return (false, Some(forced));
                }
                return (false, None);
            }
        } else {
            for &(open, close) in &[
                ("<|channel>thought", "<channel|>"),
                ("<|thought|>", "<|/thought|>"),
                ("<think>", "</think>"),
                ("<thought>", "</thought>"),
            ] {
                if let Some(open_pos) = lower_tail.find(open) {
                    let after_open = open_pos + open.len();
                    if lower_tail[after_open..].contains(close) {
                        // Opened and closed within the same piece; stay in normal state.
                        self.thought_scan_tail.clear();
                        self.at_line_start = true;
                        return (false, None);
                    }
                    self.in_thought_close = Some(close);
                    self.thought_tokens = 0;
                    self.thought_scan_tail.clear();
                    return (false, None);
                }
            }
        }

        let json_slice = if self.active {
            piece
        } else {
            self.pending_delim.push_str(piece);
            if let Some((_cut, json_start)) =
                find_state_json_start(&self.pending_delim, self.at_line_start)
            {
                self.active = true;
                let after = self.pending_delim[json_start..].to_string();
                self.pending_delim.clear();
                return (self.scan_json_braces(&after), None);
            }
            // Keep a bounded tail to catch split delimiters (`---STATE_JSON---`, `--\n```json`,
            // or bare `{\n  "scene":`) without unbounded growth.
            if self.pending_delim.len() > 96 {
                let mut drop_len = self.pending_delim.len() - 96;
                while !self.pending_delim.is_char_boundary(drop_len) {
                    drop_len -= 1;
                }
                let dropped = &self.pending_delim[..drop_len];
                for b in dropped.bytes() {
                    if b == b'\n' {
                        self.at_line_start = true;
                    } else if b != b' ' && b != b'\t' && b != b'\r' {
                        self.at_line_start = false;
                    }
                }
                self.pending_delim.drain(..drop_len);
            }
            return (false, None);
        };

        (self.scan_json_braces(json_slice), None)
    }

    fn scan_json_braces(&mut self, text: &str) -> bool {
        for ch in text.chars() {
            if self.in_string {
                if self.escaped {
                    self.escaped = false;
                } else if ch == '\\' {
                    self.escaped = true;
                } else if ch == '"' {
                    self.in_string = false;
                }
                continue;
            }
            match ch {
                '"' if self.started => {
                    self.in_string = true;
                }
                '{' => {
                    self.started = true;
                    self.depth = self.depth.saturating_add(1);
                }
                '}' if self.started => {
                    self.depth = self.depth.saturating_sub(1);
                    if self.depth == 0 {
                        return true;
                    }
                }
                _ => {}
            }
        }
        false
    }
}

fn ends_with_stop_sequence(text: &str) -> Option<&'static str> {
    TURN_STOP_CONTROL_TOKENS
        .iter()
        .copied()
        .find(|&seq| text.ends_with(seq))
}

fn run_blocking_inference(
    config: &LocalLlamaCppConfig,
    request: &CompletionRequest,
    cancel: &CancellationToken,
    on_token: Option<&TokenSink>,
) -> Result<CompletionResponse, LlmError> {
    let timeout_secs = config.timeout_secs.max(10);
    let deadline = Instant::now() + Duration::from_secs(timeout_secs);

    if cancel.is_cancelled() {
        return Err(LlmError::Cancelled {
            partial_narrative: String::new(),
            usage: UsageStats::default(),
        });
    }

    let _serial = acquire_inference_lock_cancellable(cancel, deadline, timeout_secs)?;

    if cancel.is_cancelled() {
        return Err(LlmError::Cancelled {
            partial_narrative: String::new(),
            usage: UsageStats::default(),
        });
    }

    let backend = global_backend()?;
    let model = load_or_get_cached_model(backend, config)?;

    if cancel.is_cancelled() {
        return Err(LlmError::Cancelled {
            partial_narrative: String::new(),
            usage: UsageStats::default(),
        });
    }
    if Instant::now() >= deadline {
        return Err(LlmError::Timeout(format!(
            "local model loading exceeded {timeout_secs}s timeout"
        )));
    }

    let prompt = format_prompt_for_model(&model, &config.model_name, &request.messages)?;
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

    // Use smaller prefill chunks on mobile CPUs so Stop Generating and timeout checks
    // execute frequently instead of blocking for 20-40s inside a single decode call.
    let preferred_batch = if cfg!(any(target_os = "android", target_os = "ios")) {
        128u32
    } else {
        256u32
    };
    let n_batch = preferred_batch.min(effective_ctx);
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
        if Instant::now() >= deadline {
            return Err(LlmError::Timeout(format!(
                "local prompt prefill timed out after {timeout_secs}s ({prompt_token_count} prompt tokens); try reducing Hot Window Turns or increasing Timeout in Settings"
            )));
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
    let mut tracker = JsonCompletionTracker::new(request.json_mode);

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
        if Instant::now() >= deadline {
            // If we already streamed narrative prose on a normal turn, preserve it cleanly
            // with `finish_reason = "timeout"` instead of throwing an error that erases
            // everything the player just watched generate.
            if generated_tokens > 0 && !full_output.trim().is_empty() && !request.json_mode {
                finish_reason = Some("timeout".to_string());
                break;
            }
            return Err(LlmError::Timeout(format!(
                "local generation timed out after {timeout_secs}s ({generated_tokens} tokens generated)"
            )));
        }

        let token = sampler.sample(&ctx, batch.n_tokens() - 1);
        if vocab.is_eog(token) {
            finish_reason = Some("stop".to_string());
            break;
        }

        let is_control = vocab.is_control(token);
        let control_text = if is_control {
            vocab.text(token).and_then(|c| c.to_str().ok())
        } else {
            None
        };

        // Stop immediately on any turn-end control token even if not flagged as EOG in GGUF.
        if let Some(ct) = control_text {
            if TURN_STOP_CONTROL_TOKENS.contains(&ct) {
                finish_reason = Some("stop".to_string());
                break;
            }
        }

        generated_tokens = generated_tokens.saturating_add(1);

        // Preserve thought-boundary control tokens so downstream parsers suppress thoughts
        // cleanly instead of erasing `<think>` / `<|channel>` and exposing raw reasoning text.
        let render_special = control_text
            .map(|ct| THOUGHT_BOUNDARY_TOKENS.contains(&ct))
            .unwrap_or(false);

        piece_bytes.clear();
        piece_str.clear();
        if !is_control || render_special {
            vocab.token_to_piece_into(token, &mut piece_bytes, render_special, None);
        }

        let mut json_completed = false;
        let mut forced_close_tag: Option<&'static str> = None;

        if !piece_bytes.is_empty() {
            if let Some(max_len) = decoder.max_utf8_buffer_length(piece_bytes.len()) {
                piece_str.reserve(max_len);
                let _ = decoder.decode_to_string(&piece_bytes, &mut piece_str, false);
                if !piece_str.is_empty() {
                    full_output.push_str(&piece_str);
                    if let Some(stop_seq) = ends_with_stop_sequence(&full_output) {
                        let new_len = full_output.len().saturating_sub(stop_seq.len());
                        full_output.truncate(new_len);
                        finish_reason = Some("stop".to_string());
                        break;
                    }
                    if let Some(sink) = on_token {
                        sink(&piece_str);
                    }
                    let (done_json, force_close) = tracker.observe_piece(&piece_str);
                    json_completed = done_json;
                    forced_close_tag = force_close;
                }
            }
        }

        if json_completed {
            finish_reason = Some("stop".to_string());
            break;
        }

        // Prepare next single-token decode step unless we just hit the max token cap.
        if generated_tokens >= max_gen_tokens {
            break;
        }

        batch.clear();
        batch
            .add(token, cur_pos, &[0], forced_close_tag.is_none())
            .map_err(|e| LlmError::ProviderUnavailable(format!("llama batch add failed: {e}")))?;
        cur_pos += 1;

        // If a model still got trapped inside a thought block past MAX_LOCAL_THOUGHT_TOKENS,
        // force-close the thought block directly in the KV cache so it transitions into
        // visible narrative prose immediately instead of hanging.
        if let Some(close_seq) = forced_close_tag {
            let close_tokens = vocab.tokenize(close_seq.as_bytes(), false, true);
            let remaining_slots = (effective_ctx as i32 - cur_pos).max(0) as usize;
            let inject_count = close_tokens.len().min(remaining_slots);
            if inject_count > 0 {
                for (idx, &ctok) in close_tokens[..inject_count].iter().enumerate() {
                    let is_last = idx + 1 == inject_count;
                    batch
                        .add(ctok, cur_pos, &[0], is_last)
                        .map_err(|e| {
                            LlmError::ProviderUnavailable(format!(
                                "llama thought-close batch add failed: {e}"
                            ))
                        })?;
                    cur_pos += 1;
                }
                full_output.push_str(close_seq);
                if let Some(sink) = on_token {
                    sink(close_seq);
                }
            } else {
                // Re-enable logits on the sampled token if no room to inject closing tokens.
                batch.clear();
                batch
                    .add(token, cur_pos - 1, &[0], true)
                    .map_err(|e| {
                        LlmError::ProviderUnavailable(format!("llama batch add failed: {e}"))
                    })?;
            }
        }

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

    #[test]
    fn empty_think_block_appended_even_if_prompt_mentions_think() {
        let mut rendered = "<|im_start|>user\nDo not use <think> tags.<|im_end|>\n<|im_start|>assistant\n".to_string();
        append_empty_think_block_if_needed(&mut rendered, true);
        assert!(rendered.ends_with("<|im_start|>assistant\n<think>\n\n</think>\n\n"));
    }

    #[test]
    fn json_completion_tracker_ignores_braces_in_thoughts_and_stops_on_part2_json() {
        let mut tracker = JsonCompletionTracker::new(false);
        assert_eq!(
            tracker.observe_piece("<think>\n{\"draft\": true}\n* DELIMITER: ---STATE_JSON---\n</think>\n"),
            (false, None)
        );
        assert_eq!(
            tracker.observe_piece("Snow drifts past the lantern.\n---STATE_JSON---\n"),
            (false, None)
        );
        assert_eq!(
            tracker.observe_piece("{\"scene\":{\"biome\":\"village\"},\"text\":\"a } brace\""),
            (false, None)
        );
        assert_eq!(tracker.observe_piece("}"), (true, None));
    }

    #[test]
    fn json_completion_tracker_force_closes_runaway_thought_block() {
        let mut tracker = JsonCompletionTracker::new(false);
        assert_eq!(tracker.observe_piece("<think>\n"), (false, None));
        let mut forced = None;
        for _ in 0..MAX_LOCAL_THOUGHT_TOKENS {
            let (done, f) = tracker.observe_piece("thinking ");
            assert!(!done);
            if f.is_some() {
                forced = f;
                break;
            }
        }
        assert_eq!(forced, Some("</think>\n\n"));
    }

    #[test]
    fn json_completion_tracker_stops_after_dash_and_markdown_json_fence() {
        let mut tracker = JsonCompletionTracker::new(false);
        assert_eq!(
            tracker.observe_piece("Cold air nips at your cloak.\n\n--\n```json\n"),
            (false, None)
        );
        assert_eq!(
            tracker.observe_piece("{\"scene\":{\"biome\":\"village\"},\"audio_cue\":\"none\""),
            (false, None)
        );
        assert_eq!(tracker.observe_piece("}"), (true, None));
    }

    fn mock_devices_npu_gpu_cpu() -> Vec<RuntimeBackendDevice> {
        vec![
            RuntimeBackendDevice {
                index: 0,
                name: "HTP0".to_string(),
                description: "Qualcomm Hexagon NPU v79".to_string(),
                backend: "HTP0".to_string(),
                device_kind: classify_backend_device(
                    "HTP0",
                    "HTP0",
                    "Qualcomm Hexagon NPU v79",
                    LlamaBackendDeviceType::Gpu,
                ),
                memory_total_mb: 8192,
                memory_free_mb: 6144,
            },
            RuntimeBackendDevice {
                index: 1,
                name: "Vulkan0".to_string(),
                description: "Adreno (TM) 830".to_string(),
                backend: "Vulkan".to_string(),
                device_kind: classify_backend_device(
                    "Vulkan",
                    "Vulkan0",
                    "Adreno (TM) 830",
                    LlamaBackendDeviceType::Gpu,
                ),
                memory_total_mb: 8192,
                memory_free_mb: 6144,
            },
            RuntimeBackendDevice {
                index: 2,
                name: "CPU".to_string(),
                description: "ARM64".to_string(),
                backend: "CPU".to_string(),
                device_kind: classify_backend_device(
                    "CPU",
                    "CPU",
                    "ARM64",
                    LlamaBackendDeviceType::Cpu,
                ),
                memory_total_mb: 12288,
                memory_free_mb: 6144,
            },
        ]
    }

    #[test]
    fn hexagon_htp_device_classifies_as_npu_even_when_ggml_reports_gpu_type() {
        let devs = mock_devices_npu_gpu_cpu();
        assert_eq!(devs[0].device_kind, RuntimeDeviceKind::Npu);
        assert_eq!(devs[1].device_kind, RuntimeDeviceKind::Gpu);
        assert_eq!(devs[2].device_kind, RuntimeDeviceKind::Cpu);
    }

    #[test]
    fn auto_preference_prioritizes_npu_then_gpu_then_cpu() {
        let devs = mock_devices_npu_gpu_cpu();
        let attempts = resolve_execution_attempts(LocalAcceleratorPreference::Auto, None, &devs);
        assert_eq!(attempts.len(), 3);
        assert_eq!(attempts[0].device_index, Some(0));
        assert_eq!(attempts[0].device_kind, RuntimeDeviceKind::Npu);
        assert_eq!(attempts[0].gpu_layers, DEFAULT_AUTO_OFFLOAD_LAYERS);
        assert_eq!(attempts[1].device_index, Some(1));
        assert_eq!(attempts[1].device_kind, RuntimeDeviceKind::Gpu);
        assert_eq!(attempts[2].device_index, None);
        assert_eq!(attempts[2].gpu_layers, 0);
    }

    #[test]
    fn npu_preference_records_fallback_reason_when_only_cpu_compiled() {
        let cpu_only = vec![mock_devices_npu_gpu_cpu()[2].clone()];
        let attempts = resolve_execution_attempts(LocalAcceleratorPreference::Npu, None, &cpu_only);
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts[0].device_kind, RuntimeDeviceKind::Cpu);
        assert_eq!(attempts[0].gpu_layers, 0);
        assert!(attempts[0].fallback_reason.is_some());
    }

    #[test]
    fn cpu_preference_forces_zero_offload_layers_even_with_npu_present() {
        let devs = mock_devices_npu_gpu_cpu();
        let attempts = resolve_execution_attempts(LocalAcceleratorPreference::Cpu, Some(99), &devs);
        assert_eq!(attempts.len(), 1);
        assert_eq!(attempts[0].device_index, None);
        assert_eq!(attempts[0].gpu_layers, 0);
    }

    #[test]
    fn probe_local_llama_runtime_enumerates_live_backend_devices() {
        let probe = probe_local_llama_runtime();
        assert!(probe.local_llama_compiled);
        assert!(!probe.devices.is_empty());
        assert!(!probe.diagnostic_note.is_empty());
    }

    #[test]
    fn residency_helper_and_precancelled_preload_behave_safely() {
        clear_cached_local_model();
        assert!(!is_local_model_resident());

        let cfg = LocalLlamaCppConfig::new("nonexistent.gguf", "test-model");
        let cancel = CancellationToken::new();
        cancel.cancel();
        let err = preload_local_model(&cfg, &cancel).expect_err("pre-cancelled preload must abort");
        assert!(matches!(err, LlmError::Cancelled { .. }));
        assert!(!is_local_model_resident());
    }
}

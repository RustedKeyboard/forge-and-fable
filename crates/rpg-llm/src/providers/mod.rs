pub mod openai_compat;

#[cfg(feature = "local-llama")]
pub mod local_llama;

#[cfg(feature = "mobile-npu")]
pub mod mobile_npu;

pub use openai_compat::{OpenAiCompatible, OpenAiCompatibleConfig};

#[cfg(feature = "local-llama")]
pub use local_llama::{
    clear_cached_local_model, is_local_model_resident, last_active_local_backend,
    preload_local_model, probe_local_llama_runtime, LocalLlamaCpp, LocalLlamaCppConfig,
    DEFAULT_AUTO_OFFLOAD_LAYERS,
};

#[cfg(feature = "mobile-npu")]
pub use mobile_npu::{MobileNpuBridge, MobileNpuConfig};

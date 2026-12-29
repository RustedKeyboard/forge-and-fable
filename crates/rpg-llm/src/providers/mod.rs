pub mod openai_compat;

#[cfg(feature = "local-llama")]
pub mod local_llama;

#[cfg(feature = "mobile-npu")]
pub mod mobile_npu;

pub use openai_compat::{OpenAiCompatible, OpenAiCompatibleConfig};

#[cfg(feature = "local-llama")]
pub use local_llama::{clear_cached_local_model, LocalLlamaCpp, LocalLlamaCppConfig};

#[cfg(feature = "mobile-npu")]
pub use mobile_npu::{MobileNpuBridge, MobileNpuConfig};

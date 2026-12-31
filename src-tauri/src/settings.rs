use std::path::Path;

use rpg_llm::{
    LlmProvider, LocalAcceleratorPreference, OpenAiCompatible, OpenAiCompatibleConfig,
    PricingRates, TurnExecutionConfig,
};
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::secret_store::{api_key_slot, image_api_key_slot, SecretStore};

pub const DEFAULT_PROFILE_ID: &str = "default";
pub const DEFAULT_OPENAI_BASE_URL: &str = "https://api.openai.com/v1";
pub const DEFAULT_OLLAMA_BASE_URL: &str = "http://localhost:11434/v1";
pub const DEFAULT_FORGE_BASE_URL: &str = "http://127.0.0.1:7860";
pub const DEFAULT_COMFYUI_BASE_URL: &str = "http://127.0.0.1:8188";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LlmProviderKind {
    OpenAiCompatible,
    Ollama,
    LocalLlamaCpp,
    MobileNpu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImageProviderKind {
    #[default]
    Disabled,
    ComfyUi,
    Automatic1111Forge,
    OpenAiCompatible,
    LocalOnDevice,
}

impl ImageProviderKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Disabled => "disabled",
            Self::ComfyUi => "comfy_ui",
            Self::Automatic1111Forge => "automatic1111_forge",
            Self::OpenAiCompatible => "open_ai_compatible",
            Self::LocalOnDevice => "local_on_device",
        }
    }
}

fn default_true() -> bool {
    true
}

/// Optional async AI scene art settings (default: disabled -> 100% offline modular visuals).
/// Any BYOK image API key lives strictly in `SecretStore` under `image_api_key:<profile_id>`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ImageArtSettings {
    pub enabled: bool,
    pub provider_kind: ImageProviderKind,
    pub profile_id: String,
    pub base_url: String,
    pub model: String,
    pub width: u32,
    pub height: u32,
    pub steps: u32,
    pub cfg_scale: f32,
    pub timeout_secs: u64,
    pub negative_prompt: String,
    pub auto_generate_on_turn: bool,
    pub local_model_path: Option<String>,
    pub local_taesd_path: Option<String>,
    #[serde(default = "default_true")]
    pub vae_tiling: bool,
    #[serde(default = "default_true")]
    pub evict_llm_before_generation: bool,
}

impl Default for ImageArtSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            provider_kind: ImageProviderKind::Disabled,
            profile_id: DEFAULT_PROFILE_ID.to_string(),
            base_url: DEFAULT_FORGE_BASE_URL.to_string(),
            model: String::new(),
            width: 768,
            height: 448,
            steps: 20,
            cfg_scale: 6.5,
            timeout_secs: 90,
            negative_prompt: "text, watermark, signature, modern UI, blurry, lowres".to_string(),
            auto_generate_on_turn: false,
            local_model_path: None,
            local_taesd_path: None,
            vae_tiling: true,
            evict_llm_before_generation: true,
        }
    }
}

impl ImageArtSettings {
    pub fn validate(&self) -> Result<(), AppError> {
        let _ = image_api_key_slot(&self.profile_id)?;
        if !(256..=1536).contains(&self.width) || !(256..=1536).contains(&self.height) {
            return Err(AppError::Config(
                "image art width and height must be between 256 and 1536".into(),
            ));
        }
        if !(1..=60).contains(&self.steps) {
            return Err(AppError::Config(
                "image art steps must be between 1 and 60".into(),
            ));
        }
        if !(0.0..=20.0).contains(&self.cfg_scale) {
            return Err(AppError::Config(
                "image art cfg_scale must be between 0.0 and 20.0".into(),
            ));
        }
        if self.timeout_secs == 0 {
            return Err(AppError::Config(
                "image art timeout_secs must be greater than zero".into(),
            ));
        }
        if self.enabled
            && matches!(
                self.provider_kind,
                ImageProviderKind::ComfyUi
                    | ImageProviderKind::Automatic1111Forge
                    | ImageProviderKind::OpenAiCompatible
            )
        {
            let trimmed = self.base_url.trim();
            if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
                return Err(AppError::Config(
                    "image art base_url must start with http:// or https://".into(),
                ));
            }
        }
        Ok(())
    }
}

/// Persisted audio & tactile feedback preferences.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AudioSettings {
    pub muted: bool,
    pub master_volume: f32,
    pub ambience_volume: f32,
    pub sfx_volume: f32,
    pub dice_3d_enabled: bool,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self {
            muted: false,
            master_volume: 0.7,
            ambience_volume: 0.45,
            sfx_volume: 0.8,
            dice_3d_enabled: true,
        }
    }
}

impl AudioSettings {
    pub fn validate(&self) -> Result<(), AppError> {
        for (name, v) in [
            ("master_volume", self.master_volume),
            ("ambience_volume", self.ambience_volume),
            ("sfx_volume", self.sfx_volume),
        ] {
            if !(0.0..=1.0).contains(&v) {
                return Err(AppError::Config(format!(
                    "{name} must be between 0.0 and 1.0"
                )));
            }
        }
        Ok(())
    }
}

/// Persisted P2P multiplayer preferences (`iroh` QUIC + self-hosted relay fallback).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MultiplayerSettings {
    pub display_name: String,
    pub max_party_size: u8,
    pub enable_lan_mdns: bool,
    pub enable_nostr_signaling: bool,
    pub nostr_relays: Vec<String>,
    /// Self-hosted `iroh-relay` URL (default: `https://ffrelay.rustedkeyboard.com/`).
    /// Empty string disables relay usage (LAN-only). Overridable via `FORGE_FABLE_RELAY_URL`.
    pub relay_url: String,
    pub auto_sync_scene_art: bool,
}

impl Default for MultiplayerSettings {
    fn default() -> Self {
        Self {
            display_name: "Adventurer".to_string(),
            max_party_size: 4,
            enable_lan_mdns: true,
            enable_nostr_signaling: true,
            nostr_relays: rpg_net::DEFAULT_NOSTR_RELAYS
                .iter()
                .map(|r| (*r).to_string())
                .collect(),
            relay_url: rpg_net::DEFAULT_RELAY_URL.to_string(),
            auto_sync_scene_art: true,
        }
    }
}

impl MultiplayerSettings {
    /// Resolves effective `iroh` relay settings, honoring `FORGE_FABLE_RELAY_URL` /
    /// `IROH_RELAY_URL` / `FORGE_FABLE_RELAY_AUTH_TOKEN` environment overrides.
    pub fn effective_relay_settings(&self) -> rpg_net::IrohRelaySettings {
        rpg_net::IrohRelaySettings::resolve(Some(&self.relay_url), None)
    }

    pub fn validate(&self) -> Result<(), AppError> {
        let name = self.display_name.trim();
        if name.is_empty() || name.chars().count() > 48 {
            return Err(AppError::Config(
                "multiplayer display_name must be 1..=48 characters".into(),
            ));
        }
        if !(2..=6).contains(&self.max_party_size) {
            return Err(AppError::Config(
                "multiplayer max_party_size must be between 2 and 6".into(),
            ));
        }
        for relay in &self.nostr_relays {
            let trimmed = relay.trim();
            if !trimmed.starts_with("wss://") && !trimmed.starts_with("ws://") {
                return Err(AppError::Config(format!(
                    "multiplayer nostr relay '{trimmed}' must start with wss:// or ws://"
                )));
            }
        }
        let relay_trimmed = self.relay_url.trim();
        if !relay_trimmed.is_empty() {
            rpg_net::validate_relay_url(relay_trimmed)
                .map_err(|e| AppError::Config(e.to_string()))?;
        }
        Ok(())
    }
}

/// Non-secret user settings persisted to `<app_data_dir>/settings.json`.
/// API keys are NEVER stored in this struct or serialized to JSON; they live strictly
/// in `SecretStore` indexed by `profile_id`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AppSettings {
    pub provider_kind: LlmProviderKind,
    pub profile_id: String,
    pub base_url: String,
    pub model: String,
    pub timeout_secs: u64,
    pub temperature: f32,
    pub max_tokens: u32,
    pub repair_max_tokens: u32,
    pub enable_json_repair: bool,
    pub pricing: Option<PricingRates>,
    pub graphics_modular: bool,
    pub hot_window_turns: u64,
    pub local_model_path: Option<String>,
    #[serde(default)]
    pub local_accelerator: LocalAcceleratorPreference,
    #[serde(default)]
    pub local_gpu_layers: Option<u32>,
    #[serde(default)]
    pub image_art: ImageArtSettings,
    #[serde(default)]
    pub audio: AudioSettings,
    #[serde(default)]
    pub multiplayer: MultiplayerSettings,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            provider_kind: LlmProviderKind::Ollama,
            profile_id: DEFAULT_PROFILE_ID.to_string(),
            base_url: DEFAULT_OLLAMA_BASE_URL.to_string(),
            model: "llama3.1:8b".to_string(),
            timeout_secs: 180,
            temperature: 0.7,
            max_tokens: 1024,
            repair_max_tokens: 512,
            enable_json_repair: true,
            pricing: None,
            graphics_modular: true,
            hot_window_turns: 6,
            local_model_path: None,
            local_accelerator: LocalAcceleratorPreference::Auto,
            local_gpu_layers: None,
            image_art: ImageArtSettings::default(),
            audio: AudioSettings::default(),
            multiplayer: MultiplayerSettings::default(),
        }
    }
}

impl AppSettings {
    pub fn load_or_default(path: &Path) -> Result<Self, AppError> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let raw = std::fs::read_to_string(path)?;
        let settings: Self = serde_json::from_str(&raw)?;
        settings.validate()?;
        Ok(settings)
    }

    pub fn save(&self, path: &Path) -> Result<(), AppError> {
        self.validate()?;
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let json = serde_json::to_string_pretty(self)?;
        std::fs::write(path, json)?;
        self.image_art.validate()?;
        self.audio.validate()?;
        self.multiplayer.validate()?;
        Ok(())
    }

    pub fn validate(&self) -> Result<(), AppError> {
        let _ = api_key_slot(&self.profile_id)?;
        if self.model.trim().is_empty() {
            return Err(AppError::Config("model cannot be empty".into()));
        }
        if self.timeout_secs == 0 {
            return Err(AppError::Config(
                "timeout_secs must be greater than zero".into(),
            ));
        }
        if !(0.0..=2.0).contains(&self.temperature) {
            return Err(AppError::Config(
                "temperature must be between 0.0 and 2.0".into(),
            ));
        }
        if self.max_tokens == 0 {
            return Err(AppError::Config(
                "max_tokens must be greater than zero".into(),
            ));
        }
        if matches!(
            self.provider_kind,
            LlmProviderKind::OpenAiCompatible | LlmProviderKind::Ollama
        ) {
            let trimmed = self.base_url.trim();
            if !trimmed.starts_with("http://") && !trimmed.starts_with("https://") {
                return Err(AppError::Config(
                    "base_url must start with http:// or https://".into(),
                ));
            }
        }
        self.image_art.validate()?;
        self.audio.validate()?;
        self.multiplayer.validate()?;
        Ok(())
    }

    pub fn turn_execution_config(&self) -> TurnExecutionConfig {
        TurnExecutionConfig {
            temperature: self.temperature,
            max_tokens: self.max_tokens,
            repair_max_tokens: self.repair_max_tokens,
            enable_json_repair: self.enable_json_repair,
        }
    }

    /// Instantiates the configured `LlmProvider`, loading any required BYOK API key
    /// securely from `SecretStore`.
    pub fn build_provider(&self, secrets: &dyn SecretStore) -> Result<Box<dyn LlmProvider>, AppError> {
        self.validate()?;
        match self.provider_kind {
            LlmProviderKind::OpenAiCompatible => {
                let slot = api_key_slot(&self.profile_id)?;
                let api_key = secrets.get_secret(&slot)?;
                let is_local_http = self.base_url.starts_with("http://localhost")
                    || self.base_url.starts_with("http://127.0.0.1");
                if api_key.as_deref().map(str::trim).unwrap_or("").is_empty() && !is_local_http {
                    return Err(AppError::Config(format!(
                        "API key is not configured in SecretStore for profile '{}'",
                        self.profile_id
                    )));
                }
                let mut cfg = OpenAiCompatibleConfig::new(self.base_url.clone(), self.model.clone())
                    .with_api_key(api_key)
                    .with_timeout_secs(self.timeout_secs);
                if let Some(pricing) = self.pricing {
                    cfg = cfg.with_pricing(pricing);
                }
                Ok(Box::new(OpenAiCompatible::new(cfg)?))
            }
            LlmProviderKind::Ollama => {
                let mut cfg = OpenAiCompatibleConfig::ollama(
                    self.model.clone(),
                    Some(self.base_url.clone()),
                )
                .with_timeout_secs(self.timeout_secs);
                if let Some(pricing) = self.pricing {
                    cfg = cfg.with_pricing(pricing);
                }
                Ok(Box::new(OpenAiCompatible::new(cfg)?))
            }
            LlmProviderKind::LocalLlamaCpp => {
                let Some(ref path_str) = self.local_model_path else {
                    return Err(AppError::Config(
                        "No local GGUF model selected. Download a model in Settings → On-Device Models first."
                            .into(),
                    ));
                };
                if !Path::new(path_str).exists() {
                    return Err(AppError::Config(format!(
                        "Configured local GGUF model file not found at '{path_str}'"
                    )));
                }
                #[cfg(feature = "local-llama")]
                {
                    let mut cfg = rpg_llm::LocalLlamaCppConfig::new(path_str, self.model.clone())
                        .with_accelerator_preference(self.local_accelerator)
                        .with_gpu_layers_opt(self.local_gpu_layers)
                        .with_timeout_secs(self.timeout_secs);
                    if let Ok(catalog) = crate::hardware_profiler::load_mobile_model_catalog() {
                        if let Some((_, spec)) =
                            crate::hardware_profiler::find_catalog_model(&catalog, &self.model)
                        {
                            cfg = cfg.with_context_size(spec.recommended_ctx);
                        }
                    }
                    Ok(Box::new(rpg_llm::LocalLlamaCpp::new(cfg)?))
                }
                #[cfg(not(feature = "local-llama"))]
                {
                    Err(AppError::Config(format!(
                        "Local GGUF '{}' is verified at '{}', but this binary was built without `--features local-llama` native inference bindings.",
                        self.model, path_str
                    )))
                }
            }
            LlmProviderKind::MobileNpu => {
                #[cfg(feature = "local-llama")]
                {
                    if let Some(ref path_str) = self.local_model_path {
                        if Path::new(path_str).exists() {
                            let effective_pref = match self.local_accelerator {
                                LocalAcceleratorPreference::Auto => LocalAcceleratorPreference::Npu,
                                explicit => explicit,
                            };
                            let mut cfg =
                                rpg_llm::LocalLlamaCppConfig::new(path_str, self.model.clone())
                                    .with_accelerator_preference(effective_pref)
                                    .with_gpu_layers_opt(self.local_gpu_layers)
                                    .with_timeout_secs(self.timeout_secs);
                            if let Ok(catalog) =
                                crate::hardware_profiler::load_mobile_model_catalog()
                            {
                                if let Some((_, spec)) =
                                    crate::hardware_profiler::find_catalog_model(
                                        &catalog,
                                        &self.model,
                                    )
                                {
                                    cfg = cfg.with_context_size(spec.recommended_ctx);
                                }
                            }
                            return Ok(Box::new(rpg_llm::LocalLlamaCpp::new(cfg)?));
                        }
                    }
                }
                #[cfg(feature = "mobile-npu")]
                {
                    let cfg = rpg_llm::MobileNpuConfig::new(self.model.clone());
                    Ok(Box::new(rpg_llm::MobileNpuBridge::new(cfg)?))
                }
                #[cfg(not(feature = "mobile-npu"))]
                {
                    Err(AppError::Config(format!(
                        "No downloaded local GGUF found for '{}' (and Mobile NPU runtime requires `--features mobile-npu`). Download & activate a model in Settings → On-Device Models.",
                        self.model
                    )))
                }
            }
        }
    }
}

/// Safe projection of settings returned over IPC to the frontend (never includes API keys).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PublicSettingsView {
    pub settings: AppSettings,
    pub has_api_key: bool,
    pub has_image_api_key: bool,
    pub secret_store_backend: String,
    pub db_path: String,
    pub exports_dir: String,
    pub models_dir: String,
}

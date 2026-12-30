use rpg_core::CoreError;
use rpg_llm::LlmError;
use rpg_net::NetError;
use serde::{Serialize, Serializer};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum AppError {
    #[error(transparent)]
    Core(#[from] CoreError),

    #[error(transparent)]
    Llm(#[from] LlmError),

    #[error("secret store error: {0}")]
    SecretStore(String),

    #[error("secret store backend unavailable: {0}")]
    SecretStoreUnavailable(String),

    #[error("configuration error: {0}")]
    Config(String),

    #[error("invalid request: {0}")]
    InvalidInput(String),

    #[error("path resolution error: {0}")]
    Path(String),

    #[error("filesystem error: {0}")]
    Io(#[from] std::io::Error),

    #[error("serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    #[error("channel send error: {0}")]
    Channel(String),

    #[error("internal state lock error: {0}")]
    LockPoisoned(String),

    #[error("operation already in progress for stream '{0}'")]
    StreamBusy(String),

    #[error("no previous player turn available to regenerate")]
    NothingToRegenerate,

    #[error("scene art error: {0}")]
    ImageArt(String),

    #[error("database error: {0}")]
    Database(String),

    #[error("http error: {0}")]
    Http(#[from] reqwest::Error),

    #[error("model not found: {0}")]
    ModelNotFound(String),

    #[error("insufficient storage: {0}")]
    InsufficientStorage(String),

    #[error("SHA-256 checksum mismatch (expected {expected}, got {actual})")]
    ChecksumMismatch { expected: String, actual: String },

    #[error("model download error: {0}")]
    DownloadFailed(String),

    #[error("mobile bridge error: {0}")]
    MobileBridge(String),

    #[error(transparent)]
    Net(#[from] NetError),

    #[error("multiplayer error: {0}")]
    Multiplayer(String),

    #[error("action requires an active multiplayer session")]
    NotInMultiplayerSession,

    #[error("action is restricted to the session Host: {0}")]
    HostOnly(String),

    #[error("it is not your character's turn: {0}")]
    TurnNotYours(String),

    #[error("operation cancelled")]
    Cancelled,
}

impl AppError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::Core(err) => match err {
                CoreError::IronmanLocked(_) => "ironman_locked",
                CoreError::NothingToRewind => "nothing_to_rewind",
                CoreError::CampaignNotFound(_) => "campaign_not_found",
                CoreError::CampaignAlreadyExists(_) => "campaign_already_exists",
                CoreError::InsufficientXp { .. } => "insufficient_xp",
                CoreError::MaxLevelReached(_) => "max_level_reached",
                CoreError::SubclassRequired | CoreError::InvalidSubclassForClass { .. } => {
                    "invalid_subclass"
                }
                CoreError::AsiRequired | CoreError::InvalidAsi(_) => "invalid_asi",
                CoreError::InsufficientHitDice { .. } => "insufficient_hit_dice",
                CoreError::NotInCombat => "not_in_combat",
                CoreError::AlreadyInCombat => "already_in_combat",
                CoreError::UnsupportedBundleVersion { .. } => "unsupported_bundle_version",
                _ => "core_error",
            },
            Self::Llm(err) => match err {
                LlmError::Cancelled { .. } => "cancelled",
                LlmError::InvalidConfig(_) => "llm_invalid_config",
                LlmError::ProviderUnavailable(_) => "llm_provider_unavailable",
                LlmError::ApiStatus { .. } => "llm_api_status",
                LlmError::Http(_) => "llm_http_error",
                LlmError::Timeout(_) => "llm_timeout",
                _ => "llm_error",
            },
            Self::SecretStore(_) => "secret_store_error",
            Self::SecretStoreUnavailable(_) => "secret_store_unavailable",
            Self::Config(_) => "config_error",
            Self::InvalidInput(_) => "invalid_input",
            Self::Path(_) => "path_error",
            Self::Io(_) => "io_error",
            Self::Serialization(_) => "serialization_error",
            Self::Channel(_) => "channel_error",
            Self::LockPoisoned(_) => "lock_poisoned",
            Self::StreamBusy(_) => "stream_busy",
            Self::NothingToRegenerate => "nothing_to_regenerate",
            Self::ImageArt(_) => "image_art_error",
            Self::Database(_) => "database_error",
            Self::Http(_) => "http_error",
            Self::ModelNotFound(_) => "model_not_found",
            Self::InsufficientStorage(_) => "insufficient_storage",
            Self::ChecksumMismatch { .. } => "checksum_mismatch",
            Self::DownloadFailed(_) => "download_failed",
            Self::MobileBridge(_) => "mobile_bridge_error",
            Self::Net(err) => match err {
                NetError::HolePunchFailed { .. } => "nat_traversal_failed",
                NetError::Signaling(_) | NetError::Nostr(_) | NetError::InvalidRoomCode(_) => {
                    "multiplayer_signaling_error"
                }
                NetError::Mdns(_) => "lan_discovery_error",
                NetError::Timeout(_) => "multiplayer_timeout",
                NetError::Tls(_) | NetError::PeerUnauthorized { .. } => "multiplayer_auth_error",
                _ => "multiplayer_net_error",
            },
            Self::Multiplayer(_) => "multiplayer_error",
            Self::NotInMultiplayerSession => "not_in_multiplayer_session",
            Self::HostOnly(_) => "host_only",
            Self::TurnNotYours(_) => "turn_not_yours",
            Self::Cancelled => "cancelled",
        }
    }
}

#[derive(Serialize)]
struct SerializedAppError<'a> {
    code: &'a str,
    message: String,
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        SerializedAppError {
            code: self.code(),
            message: self.to_string(),
        }
        .serialize(serializer)
    }
}

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{SystemTime, UNIX_EPOCH};

use rpg_core::CampaignStore;
use rpg_llm::{CancellationToken, UsageStats};

use crate::error::AppError;
use crate::mobile_bridge::MobileBridgeHandle;
use crate::paths::AppPaths;
use crate::scene_art::SceneArtCache;
use crate::secret_store::{platform_secret_store, SecretStore};
use crate::settings::AppSettings;

pub struct AppState {
    pub paths: AppPaths,
    pub store: Arc<Mutex<CampaignStore>>,
    pub art_cache: Arc<Mutex<SceneArtCache>>,
    pub secrets: Arc<dyn SecretStore>,
    pub mobile_bridge: MobileBridgeHandle,
    pub settings: Arc<RwLock<AppSettings>>,
    pub active_streams: Arc<Mutex<HashMap<String, CancellationToken>>>,
    pub session_usage: Arc<Mutex<HashMap<String, UsageStats>>>,
    pub last_engine_events: Arc<Mutex<HashMap<String, Vec<String>>>>,
}

impl AppState {
    /// Initializes production application state backed by `<app_data_dir>/forge_and_fable.sqlite`,
    /// `<app_data_dir>/models`, and the platform `SecretStore` (`keyring` on desktop,
    /// `MobileKeystoreBoundary` wired to `init_mobile_plugin` on Android/iOS).
    pub fn initialize(
        paths: AppPaths,
        mobile_bridge: MobileBridgeHandle,
    ) -> Result<Self, AppError> {
        let store = CampaignStore::open(&paths.db_path)?;
        let art_cache = SceneArtCache::open(&paths.db_path)?;
        let settings = AppSettings::load_or_default(&paths.settings_path)?;
        let secrets = platform_secret_store(mobile_bridge.keystore_boundary());

        Ok(Self {
            paths,
            store: Arc::new(Mutex::new(store)),
            art_cache: Arc::new(Mutex::new(art_cache)),
            secrets,
            mobile_bridge,
            settings: Arc::new(RwLock::new(settings)),
            active_streams: Arc::new(Mutex::new(HashMap::new())),
            session_usage: Arc::new(Mutex::new(HashMap::new())),
            last_engine_events: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    /// Initializes an isolated state using in-memory SQLite + in-memory SecretStore (for tests).
    #[cfg(test)]
    pub fn new_for_test(temp_data_dir: std::path::PathBuf) -> Result<Self, AppError> {
        let paths = AppPaths::from_data_dir(temp_data_dir)?;
        let store = CampaignStore::open_in_memory()?;
        let art_cache = SceneArtCache::open_in_memory()?;
        Ok(Self {
            paths,
            store: Arc::new(Mutex::new(store)),
            art_cache: Arc::new(Mutex::new(art_cache)),
            secrets: Arc::new(crate::secret_store::InMemorySecretStore::new()),
            mobile_bridge: MobileBridgeHandle::new(),
            settings: Arc::new(RwLock::new(AppSettings::default())),
            active_streams: Arc::new(Mutex::new(HashMap::new())),
            session_usage: Arc::new(Mutex::new(HashMap::new())),
            last_engine_events: Arc::new(Mutex::new(HashMap::new())),
        })
    }

    /// Registers an in-flight stream cancellation token for `stream_key`, returning an RAII
    /// guard that automatically unregisters the slot when dropped.
    pub fn acquire_stream(&self, stream_key: &str) -> Result<(CancellationToken, StreamGuard), AppError> {
        let mut streams = self
            .active_streams
            .lock()
            .map_err(|_| AppError::LockPoisoned("active_streams".into()))?;
        if streams.contains_key(stream_key) {
            return Err(AppError::StreamBusy(stream_key.to_string()));
        }
        let token = CancellationToken::new();
        streams.insert(stream_key.to_string(), token.clone());
        Ok((
            token,
            StreamGuard {
                key: stream_key.to_string(),
                active_streams: Arc::clone(&self.active_streams),
            },
        ))
    }

    /// Cancels an active stream by key (e.g., campaign_id or `"chronicle:<campaign_id>"`).
    /// Returns `true` if a live stream was found and signalled to stop.
    pub fn cancel_stream(&self, stream_key: &str) -> Result<bool, AppError> {
        let streams = self
            .active_streams
            .lock()
            .map_err(|_| AppError::LockPoisoned("active_streams".into()))?;
        if let Some(token) = streams.get(stream_key) {
            token.cancel();
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub fn record_usage(&self, campaign_id: &str, usage: &UsageStats) -> Result<UsageStats, AppError> {
        let mut guard = self
            .session_usage
            .lock()
            .map_err(|_| AppError::LockPoisoned("session_usage".into()))?;
        let entry = guard.entry(campaign_id.to_string()).or_default();
        entry.accumulate(usage);
        Ok(entry.clone())
    }

    pub fn get_session_usage(&self, campaign_id: &str) -> Result<UsageStats, AppError> {
        let guard = self
            .session_usage
            .lock()
            .map_err(|_| AppError::LockPoisoned("session_usage".into()))?;
        Ok(guard.get(campaign_id).cloned().unwrap_or_default())
    }

    pub fn set_last_engine_events(
        &self,
        campaign_id: &str,
        events: Vec<String>,
    ) -> Result<(), AppError> {
        let mut guard = self
            .last_engine_events
            .lock()
            .map_err(|_| AppError::LockPoisoned("last_engine_events".into()))?;
        guard.insert(campaign_id.to_string(), events);
        Ok(())
    }

    pub fn get_last_engine_events(&self, campaign_id: &str) -> Result<Vec<String>, AppError> {
        let guard = self
            .last_engine_events
            .lock()
            .map_err(|_| AppError::LockPoisoned("last_engine_events".into()))?;
        Ok(guard.get(campaign_id).cloned().unwrap_or_default())
    }

    pub fn snapshot_settings(&self) -> Result<AppSettings, AppError> {
        self.settings
            .read()
            .map(|s| s.clone())
            .map_err(|_| AppError::LockPoisoned("settings".into()))
    }
}

pub struct StreamGuard {
    key: String,
    active_streams: Arc<Mutex<HashMap<String, CancellationToken>>>,
}

impl Drop for StreamGuard {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.active_streams.lock() {
            guard.remove(&self.key);
        }
    }
}

pub fn now_epoch_s() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn generate_id(prefix: &str) -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let seq = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{prefix}_{nanos:x}_{seq:x}")
}

use std::path::PathBuf;

use tauri::Manager;

use crate::error::AppError;

pub const DB_FILENAME: &str = "forge_and_fable.sqlite";
pub const SETTINGS_FILENAME: &str = "settings.json";
pub const PEER_IDENTITY_FILENAME: &str = "peer_identity.key";
pub const EXPORTS_DIRNAME: &str = "exports";
pub const MODELS_DIRNAME: &str = "models";
pub const CACHE_DIRNAME: &str = "cache";
pub const PORTRAITS_DIRNAME: &str = "portraits";

/// Canonical storage locations derived strictly from Tauri's `app_data_dir()`
/// and `app_cache_dir()` (never relative working directory paths, so desktop
/// bundles and mobile sandboxes persist reliably).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub db_path: PathBuf,
    pub settings_path: PathBuf,
    pub peer_identity_path: PathBuf,
    pub exports_dir: PathBuf,
    pub models_dir: PathBuf,
    pub portraits_dir: PathBuf,
}

impl AppPaths {
    pub fn from_data_and_cache_dirs(
        data_dir: PathBuf,
        cache_dir: PathBuf,
    ) -> Result<Self, AppError> {
        std::fs::create_dir_all(&data_dir)?;
        std::fs::create_dir_all(&cache_dir)?;
        let exports_dir = data_dir.join(EXPORTS_DIRNAME);
        std::fs::create_dir_all(&exports_dir)?;
        let models_dir = data_dir.join(MODELS_DIRNAME);
        std::fs::create_dir_all(&models_dir)?;
        let portraits_dir = data_dir.join(PORTRAITS_DIRNAME);
        std::fs::create_dir_all(&portraits_dir)?;
        std::fs::create_dir_all(cache_dir.join("art"))?;

        let db_path = data_dir.join(DB_FILENAME);
        let settings_path = data_dir.join(SETTINGS_FILENAME);
        let peer_identity_path = data_dir.join(PEER_IDENTITY_FILENAME);

        Ok(Self {
            data_dir,
            cache_dir,
            db_path,
            settings_path,
            peer_identity_path,
            exports_dir,
            models_dir,
            portraits_dir,
        })
    }

    pub fn from_data_dir(data_dir: PathBuf) -> Result<Self, AppError> {
        let cache_dir = data_dir.join(CACHE_DIRNAME);
        Self::from_data_and_cache_dirs(data_dir, cache_dir)
    }

    pub fn from_tauri_app(app: &tauri::AppHandle) -> Result<Self, AppError> {
        let data_dir = app
            .path()
            .app_data_dir()
            .map_err(|e| AppError::Path(format!("failed to resolve Tauri app_data_dir: {e}")))?;
        let cache_dir = app
            .path()
            .app_cache_dir()
            .map_err(|e| AppError::Path(format!("failed to resolve Tauri app_cache_dir: {e}")))?;
        Self::from_data_and_cache_dirs(data_dir, cache_dir)
    }
}

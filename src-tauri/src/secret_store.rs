use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use crate::error::AppError;

pub const SECRET_SERVICE_NAME: &str = "com.forgeandfable.app";

/// Validates a profile identifier used for `SecretStore` slots.
fn validate_profile_id(profile_id: &str) -> Result<&str, AppError> {
    let trimmed = profile_id.trim();
    if trimmed.is_empty()
        || trimmed.len() > 64
        || !trimmed
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return Err(AppError::InvalidInput(
            "profile_id must be 1..=64 ASCII alphanumeric, '_' or '-' characters".into(),
        ));
    }
    Ok(trimmed)
}

/// Validates and namespaces a provider profile ID into a `SecretStore` key for LLM providers.
pub fn api_key_slot(profile_id: &str) -> Result<String, AppError> {
    let trimmed = validate_profile_id(profile_id)?;
    Ok(format!("llm_api_key:{trimmed}"))
}

/// Validates and namespaces a profile ID into a `SecretStore` key for BYOK image art providers.
pub fn image_api_key_slot(profile_id: &str) -> Result<String, AppError> {
    let trimmed = validate_profile_id(profile_id)?;
    Ok(format!("image_api_key:{trimmed}"))
}

/// Platform-agnostic secure credential storage boundary.
///
/// - Desktop (Windows/macOS/Linux): OS Credential Manager / Keychain / Secret Service via `keyring`.
/// - Mobile (Android/iOS): Native Keystore / Keychain plugin boundary (`MobileKeystoreBoundary`)
///   wired in Milestone 5 without altering any IPC or business logic.
pub trait SecretStore: Send + Sync {
    fn backend_name(&self) -> &'static str;
    fn set_secret(&self, key: &str, value: &str) -> Result<(), AppError>;
    fn get_secret(&self, key: &str) -> Result<Option<String>, AppError>;
    fn delete_secret(&self, key: &str) -> Result<(), AppError>;

    fn has_secret(&self, key: &str) -> Result<bool, AppError> {
        Ok(self.get_secret(key)?.is_some())
    }
}

/// Desktop OS keyring implementation backed by `keyring` v3.
#[cfg(not(any(target_os = "android", target_os = "ios")))]
#[derive(Debug, Clone)]
pub struct DesktopKeyringStore {
    service: String,
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl Default for DesktopKeyringStore {
    fn default() -> Self {
        Self::new(SECRET_SERVICE_NAME)
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl DesktopKeyringStore {
    pub fn new(service: impl Into<String>) -> Self {
        Self {
            service: service.into(),
        }
    }

    fn entry(&self, key: &str) -> Result<keyring::Entry, AppError> {
        keyring::Entry::new(&self.service, key)
            .map_err(|e| AppError::SecretStore(format!("keyring entry init failed: {e}")))
    }
}

#[cfg(not(any(target_os = "android", target_os = "ios")))]
impl SecretStore for DesktopKeyringStore {
    fn backend_name(&self) -> &'static str {
        #[cfg(target_os = "windows")]
        {
            "windows_credential_manager"
        }
        #[cfg(target_os = "macos")]
        {
            "macos_keychain"
        }
        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            "linux_secret_service"
        }
    }

    fn set_secret(&self, key: &str, value: &str) -> Result<(), AppError> {
        if value.trim().is_empty() {
            return self.delete_secret(key);
        }
        self.entry(key)?
            .set_password(value)
            .map_err(|e| AppError::SecretStore(format!("failed to store secret: {e}")))
    }

    fn get_secret(&self, key: &str) -> Result<Option<String>, AppError> {
        match self.entry(key)?.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(AppError::SecretStore(format!(
                "failed to retrieve secret: {e}"
            ))),
        }
    }

    fn delete_secret(&self, key: &str) -> Result<(), AppError> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(AppError::SecretStore(format!(
                "failed to delete secret: {e}"
            ))),
        }
    }
}

/// Mobile Keystore (Android) / Keychain (iOS) plugin boundary.
///
/// Native mobile plugins (Milestone 5) attach a concrete delegate via `attach_delegate`.
/// Calling operations before attachment yields `AppError::SecretStoreUnavailable` rather than
/// falling back to insecure plaintext disk storage.
#[derive(Default)]
pub struct MobileKeystoreBoundary {
    delegate: RwLock<Option<Arc<dyn SecretStore>>>,
}

impl MobileKeystoreBoundary {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn attach_delegate(&self, delegate: Arc<dyn SecretStore>) -> Result<(), AppError> {
        let mut guard = self
            .delegate
            .write()
            .map_err(|_| AppError::LockPoisoned("mobile secret delegate".into()))?;
        *guard = Some(delegate);
        Ok(())
    }

    fn with_delegate<T>(&self, f: impl FnOnce(&dyn SecretStore) -> Result<T, AppError>) -> Result<T, AppError> {
        let guard = self
            .delegate
            .read()
            .map_err(|_| AppError::LockPoisoned("mobile secret delegate".into()))?;
        match guard.as_deref() {
            Some(delegate) => f(delegate),
            None => Err(AppError::SecretStoreUnavailable(
                "mobile Keystore/Keychain plugin bridge is not attached yet (wired in Milestone 5)"
                    .into(),
            )),
        }
    }
}

impl SecretStore for MobileKeystoreBoundary {
    fn backend_name(&self) -> &'static str {
        #[cfg(target_os = "android")]
        {
            "android_keystore_plugin"
        }
        #[cfg(target_os = "ios")]
        {
            "ios_keychain_plugin"
        }
        #[cfg(not(any(target_os = "android", target_os = "ios")))]
        {
            "mobile_keystore_boundary"
        }
    }

    fn set_secret(&self, key: &str, value: &str) -> Result<(), AppError> {
        self.with_delegate(|d| d.set_secret(key, value))
    }

    fn get_secret(&self, key: &str) -> Result<Option<String>, AppError> {
        self.with_delegate(|d| d.get_secret(key))
    }

    fn delete_secret(&self, key: &str) -> Result<(), AppError> {
        self.with_delegate(|d| d.delete_secret(key))
    }
}

/// Thread-safe in-memory `SecretStore` used in unit tests and ephemeral harnesses.
#[derive(Debug, Default)]
pub struct InMemorySecretStore {
    entries: RwLock<HashMap<String, String>>,
}

impl InMemorySecretStore {
    pub fn new() -> Self {
        Self::default()
    }
}

impl SecretStore for InMemorySecretStore {
    fn backend_name(&self) -> &'static str {
        "in_memory_test_store"
    }

    fn set_secret(&self, key: &str, value: &str) -> Result<(), AppError> {
        let mut guard = self
            .entries
            .write()
            .map_err(|_| AppError::LockPoisoned("in-memory secret store".into()))?;
        if value.trim().is_empty() {
            guard.remove(key);
        } else {
            guard.insert(key.to_string(), value.to_string());
        }
        Ok(())
    }

    fn get_secret(&self, key: &str) -> Result<Option<String>, AppError> {
        let guard = self
            .entries
            .read()
            .map_err(|_| AppError::LockPoisoned("in-memory secret store".into()))?;
        Ok(guard.get(key).cloned())
    }

    fn delete_secret(&self, key: &str) -> Result<(), AppError> {
        let mut guard = self
            .entries
            .write()
            .map_err(|_| AppError::LockPoisoned("in-memory secret store".into()))?;
        guard.remove(key);
        Ok(())
    }
}

/// Returns the platform-appropriate `SecretStore` implementation, sharing the supplied
/// `MobileKeystoreBoundary` on Android/iOS so the native Tauri mobile plugin delegate
/// attaches directly to the active store.
pub fn platform_secret_store(
    mobile_boundary: Arc<MobileKeystoreBoundary>,
) -> Arc<dyn SecretStore> {
    #[cfg(not(any(target_os = "android", target_os = "ios")))]
    {
        let _ = mobile_boundary;
        Arc::new(DesktopKeyringStore::default())
    }

    #[cfg(any(target_os = "android", target_os = "ios"))]
    {
        mobile_boundary
    }
}

/// Returns the platform-appropriate `SecretStore` implementation.
pub fn default_secret_store() -> Arc<dyn SecretStore> {
    platform_secret_store(Arc::new(MobileKeystoreBoundary::new()))
}

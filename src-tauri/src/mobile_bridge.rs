use std::sync::{Arc, RwLock};

use serde::{Deserialize, Serialize};
use tauri::plugin::{Builder as PluginBuilder, TauriPlugin};
use tauri::Runtime;

use crate::error::AppError;
use crate::secret_store::{MobileKeystoreBoundary, SecretStore, SECRET_SERVICE_NAME};

/// Plugin identifier registered across Rust, Android (Kotlin), and iOS (Swift).
pub const MOBILE_PLUGIN_NAME: &str = "forge-fable-mobile";
pub const ANDROID_PLUGIN_PACKAGE: &str = "com.forgeandfable.app";
pub const ANDROID_PLUGIN_CLASS: &str = "ForgeFableMobilePlugin";

/// Hardware telemetry returned by the native Android/iOS plugin when available.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NativeHardwareSnapshot {
    pub total_ram_mb: Option<u64>,
    pub available_ram_mb: Option<u64>,
    pub free_disk_mb: Option<u64>,
    pub total_disk_mb: Option<u64>,
    pub soc_name: Option<String>,
    pub soc_manufacturer: Option<String>,
    pub soc_model: Option<String>,
    pub accelerator: Option<String>,
    pub os_version: Option<String>,
    pub low_memory_device: Option<bool>,
    pub npu_detected: Option<bool>,
    pub npu_name: Option<String>,
    pub has_vulkan: Option<bool>,
    pub has_hexagon_rpc: Option<bool>,
    pub has_hexagon_skels: Option<bool>,
    pub hexagon_adsp_path_configured: Option<bool>,
    pub native_library_dir: Option<String>,
}

/// Download lifecycle notification sent across the native mobile plugin boundary
/// (used on Android/iOS to hold keep-awake / foreground transfer guards).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MobileDownloadGuardState {
    pub model_id: String,
    pub active: bool,
    pub downloaded_bytes: u64,
    pub total_bytes: Option<u64>,
}

/// Snapshot of on-device QNN HTP & LiteRT background-removal readiness from native Kotlin.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct NativeArtProbeSnapshot {
    pub qnn_htp_ready: bool,
    pub detected_soc: Option<String>,
    pub installed_qnn_packs: Vec<String>,
    pub bg_remover_ready: bool,
    pub bg_remover_path: Option<String>,
    pub available_ram_mb: Option<u64>,
    pub notes: Option<String>,
}

/// Request payload dispatched to `ForgeFableMobilePlugin.runQnnArt`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeQnnArtPayload {
    pub kind: String,
    pub pack_dir: String,
    pub prompt: String,
    pub negative_prompt: String,
    pub width: u32,
    pub height: u32,
    pub steps: u32,
    pub seed: i64,
    pub output_path: String,
    pub output_format: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeQnnArtOutput {
    pub file_path: String,
    pub backend_label: Option<String>,
}

/// Request payload dispatched to `ForgeFableMobilePlugin.removeBackground`.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeBgRemovePayload {
    pub input_path: String,
    pub output_path: String,
    pub model_path: Option<String>,
    pub release_after: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NativeBgRemoveOutput {
    pub file_path: String,
    pub cutout_applied: bool,
}

/// Platform-agnostic bridge to native Android (Kotlin) / iOS (Swift) plugin capabilities.
///
/// Desktop builds use `DesktopNoopMobileBridge`, while Android/iOS builds wire
/// `TauriNativeMobileBridge` via `init_mobile_plugin()` and automatically attach
/// its Keystore/Keychain delegate into `MobileKeystoreBoundary`.
pub trait MobilePlatformBridge: Send + Sync {
    fn bridge_name(&self) -> &'static str;
    fn is_native_mobile(&self) -> bool;

    fn set_native_secret(&self, service: &str, key: &str, value: &str) -> Result<(), AppError>;
    fn get_native_secret(&self, service: &str, key: &str) -> Result<Option<String>, AppError>;
    fn delete_native_secret(&self, service: &str, key: &str) -> Result<(), AppError>;

    fn probe_native_hardware(&self) -> Result<Option<NativeHardwareSnapshot>, AppError> {
        Ok(None)
    }

    fn set_download_guard(&self, _state: &MobileDownloadGuardState) -> Result<(), AppError> {
        Ok(())
    }

    /// Acquires or releases the Android `WifiManager.MulticastLock` required to receive
    /// LAN mDNS (`_forgefable._udp.local.`) multicast packets while hosting or scanning.
    /// No-op on Desktop and iOS (iOS uses `NSLocalNetworkUsageDescription` + `NSBonjourServices`).
    fn set_multicast_lock(&self, _enabled: bool) -> Result<(), AppError> {
        Ok(())
    }

    fn probe_native_art(
        &self,
        _models_dir: &str,
    ) -> Result<Option<NativeArtProbeSnapshot>, AppError> {
        Ok(None)
    }

    fn run_qnn_art(
        &self,
        _payload: &NativeQnnArtPayload,
    ) -> Result<NativeQnnArtOutput, AppError> {
        Err(AppError::MobileBridge(
            "QNN HTP art runtime is only available on flagship Snapdragon Android devices".into(),
        ))
    }

    fn remove_background(
        &self,
        _payload: &NativeBgRemovePayload,
    ) -> Result<NativeBgRemoveOutput, AppError> {
        Err(AppError::MobileBridge(
            "LiteRT background removal is only available on Android devices".into(),
        ))
    }

    fn cancel_native_art(&self) -> Result<(), AppError> {
        Ok(())
    }
}

/// Adapter that plugs any `MobilePlatformBridge` into `MobileKeystoreBoundary` as a `SecretStore`.
pub struct MobilePluginSecretStore {
    service: String,
    bridge: Arc<dyn MobilePlatformBridge>,
}

impl MobilePluginSecretStore {
    pub fn new(service: impl Into<String>, bridge: Arc<dyn MobilePlatformBridge>) -> Self {
        Self {
            service: service.into(),
            bridge,
        }
    }
}

impl SecretStore for MobilePluginSecretStore {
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
            self.bridge.bridge_name()
        }
    }

    fn set_secret(&self, key: &str, value: &str) -> Result<(), AppError> {
        if value.trim().is_empty() {
            return self.delete_secret(key);
        }
        self.bridge.set_native_secret(&self.service, key, value)
    }

    fn get_secret(&self, key: &str) -> Result<Option<String>, AppError> {
        self.bridge.get_native_secret(&self.service, key)
    }

    fn delete_secret(&self, key: &str) -> Result<(), AppError> {
        self.bridge.delete_native_secret(&self.service, key)
    }
}

/// Desktop fallback bridge (no-op for hardware/download guards, refuses native mobile secret calls).
#[derive(Debug, Default)]
pub struct DesktopNoopMobileBridge;

impl MobilePlatformBridge for DesktopNoopMobileBridge {
    fn bridge_name(&self) -> &'static str {
        "desktop_noop_bridge"
    }

    fn is_native_mobile(&self) -> bool {
        false
    }

    fn set_native_secret(&self, _service: &str, _key: &str, _value: &str) -> Result<(), AppError> {
        Err(AppError::SecretStoreUnavailable(
            "desktop builds use OS keyring directly instead of mobile Keystore/Keychain plugin"
                .into(),
        ))
    }

    fn get_native_secret(&self, _service: &str, _key: &str) -> Result<Option<String>, AppError> {
        Err(AppError::SecretStoreUnavailable(
            "desktop builds use OS keyring directly instead of mobile Keystore/Keychain plugin"
                .into(),
        ))
    }

    fn delete_native_secret(&self, _service: &str, _key: &str) -> Result<(), AppError> {
        Err(AppError::SecretStoreUnavailable(
            "desktop builds use OS keyring directly instead of mobile Keystore/Keychain plugin"
                .into(),
        ))
    }
}

/// Shared holder allowing `init_mobile_plugin()` (during Tauri plugin setup) to register the live
/// native mobile bridge and immediately wire `MobileKeystoreBoundary`.
#[derive(Clone)]
pub struct MobileBridgeHandle {
    inner: Arc<RwLock<Arc<dyn MobilePlatformBridge>>>,
    keystore_boundary: Arc<MobileKeystoreBoundary>,
}

impl Default for MobileBridgeHandle {
    fn default() -> Self {
        Self::new()
    }
}

impl MobileBridgeHandle {
    pub fn new() -> Self {
        Self {
            inner: Arc::new(RwLock::new(Arc::new(DesktopNoopMobileBridge))),
            keystore_boundary: Arc::new(MobileKeystoreBoundary::new()),
        }
    }

    /// Attaches a concrete `MobilePlatformBridge` and wires it into `MobileKeystoreBoundary`
    /// so all `SecretStore` operations route to native Android Keystore / iOS Keychain.
    pub fn attach_bridge(&self, bridge: Arc<dyn MobilePlatformBridge>) -> Result<(), AppError> {
        {
            let mut guard = self
                .inner
                .write()
                .map_err(|_| AppError::LockPoisoned("mobile_bridge".into()))?;
            *guard = Arc::clone(&bridge);
        }
        let secret_delegate = Arc::new(MobilePluginSecretStore::new(SECRET_SERVICE_NAME, bridge));
        self.keystore_boundary.attach_delegate(secret_delegate)?;
        Ok(())
    }

    pub fn current_bridge(&self) -> Result<Arc<dyn MobilePlatformBridge>, AppError> {
        self.inner
            .read()
            .map(|g| Arc::clone(&*g))
            .map_err(|_| AppError::LockPoisoned("mobile_bridge".into()))
    }

    pub fn keystore_boundary(&self) -> Arc<MobileKeystoreBoundary> {
        Arc::clone(&self.keystore_boundary)
    }

    pub fn probe_native_hardware(&self) -> Option<NativeHardwareSnapshot> {
        self.current_bridge()
            .ok()
            .and_then(|b| b.probe_native_hardware().ok().flatten())
    }

    pub fn set_download_guard(&self, state: &MobileDownloadGuardState) {
        if let Ok(bridge) = self.current_bridge() {
            let _ = bridge.set_download_guard(state);
        }
    }

    pub fn set_multicast_lock(&self, enabled: bool) {
        if let Ok(bridge) = self.current_bridge() {
            let _ = bridge.set_multicast_lock(enabled);
        }
    }

    pub fn probe_native_art(&self, models_dir: &str) -> Option<NativeArtProbeSnapshot> {
        self.current_bridge()
            .ok()
            .and_then(|b| b.probe_native_art(models_dir).ok().flatten())
    }

    pub fn run_qnn_art(
        &self,
        payload: &NativeQnnArtPayload,
    ) -> Result<NativeQnnArtOutput, AppError> {
        self.current_bridge()?.run_qnn_art(payload)
    }

    pub fn remove_background(
        &self,
        payload: &NativeBgRemovePayload,
    ) -> Result<NativeBgRemoveOutput, AppError> {
        self.current_bridge()?.remove_background(payload)
    }

    pub fn cancel_native_art(&self) {
        if let Ok(bridge) = self.current_bridge() {
            let _ = bridge.cancel_native_art();
        }
    }
}

#[cfg(mobile)]
mod native_impl {
    use super::*;
    use tauri::plugin::PluginHandle;

    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct SetSecretPayload<'a> {
        service: &'a str,
        key: &'a str,
        value: &'a str,
    }

    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct KeyPayload<'a> {
        service: &'a str,
        key: &'a str,
    }

    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct GetSecretResponse {
        value: Option<String>,
    }

    pub struct TauriNativeMobileBridge<R: Runtime> {
        handle: PluginHandle<R>,
    }

    impl<R: Runtime> TauriNativeMobileBridge<R> {
        pub fn new(handle: PluginHandle<R>) -> Self {
            Self { handle }
        }
    }

    impl<R: Runtime> MobilePlatformBridge for TauriNativeMobileBridge<R> {
        fn bridge_name(&self) -> &'static str {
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
                "tauri_mobile_plugin"
            }
        }

        fn is_native_mobile(&self) -> bool {
            true
        }

        fn set_native_secret(
            &self,
            service: &str,
            key: &str,
            value: &str,
        ) -> Result<(), AppError> {
            self.handle
                .run_mobile_plugin::<serde_json::Value>(
                    "setSecret",
                    SetSecretPayload {
                        service,
                        key,
                        value,
                    },
                )
                .map(|_| ())
                .map_err(|e| AppError::SecretStore(format!("native setSecret failed: {e}")))
        }

        fn get_native_secret(&self, service: &str, key: &str) -> Result<Option<String>, AppError> {
            let resp: GetSecretResponse = self
                .handle
                .run_mobile_plugin("getSecret", KeyPayload { service, key })
                .map_err(|e| AppError::SecretStore(format!("native getSecret failed: {e}")))?;
            Ok(resp.value)
        }

        fn delete_native_secret(&self, service: &str, key: &str) -> Result<(), AppError> {
            self.handle
                .run_mobile_plugin::<serde_json::Value>(
                    "deleteSecret",
                    KeyPayload { service, key },
                )
                .map(|_| ())
                .map_err(|e| AppError::SecretStore(format!("native deleteSecret failed: {e}")))
        }

        fn probe_native_hardware(&self) -> Result<Option<NativeHardwareSnapshot>, AppError> {
            let snap: NativeHardwareSnapshot = self
                .handle
                .run_mobile_plugin("getDeviceHardwareInfo", serde_json::json!({}))
                .map_err(|e| {
                    AppError::MobileBridge(format!("native getDeviceHardwareInfo failed: {e}"))
                })?;
            Ok(Some(snap))
        }

        fn set_download_guard(&self, state: &MobileDownloadGuardState) -> Result<(), AppError> {
            self.handle
                .run_mobile_plugin::<serde_json::Value>("setDownloadGuard", state)
                .map(|_| ())
                .map_err(|e| AppError::MobileBridge(format!("native setDownloadGuard failed: {e}")))
        }

        fn set_multicast_lock(&self, enabled: bool) -> Result<(), AppError> {
            self.handle
                .run_mobile_plugin::<serde_json::Value>(
                    "setMulticastLock",
                    serde_json::json!({ "enabled": enabled }),
                )
                .map(|_| ())
                .map_err(|e| AppError::MobileBridge(format!("native setMulticastLock failed: {e}")))
        }

        fn probe_native_art(
            &self,
            models_dir: &str,
        ) -> Result<Option<NativeArtProbeSnapshot>, AppError> {
            let snap: NativeArtProbeSnapshot = self
                .handle
                .run_mobile_plugin(
                    "probeNativeArt",
                    serde_json::json!({ "modelsDir": models_dir }),
                )
                .map_err(|e| AppError::MobileBridge(format!("native probeNativeArt failed: {e}")))?;
            Ok(Some(snap))
        }

        fn run_qnn_art(
            &self,
            payload: &NativeQnnArtPayload,
        ) -> Result<NativeQnnArtOutput, AppError> {
            self.handle
                .run_mobile_plugin("runQnnArt", payload)
                .map_err(|e| AppError::MobileBridge(format!("native runQnnArt failed: {e}")))
        }

        fn remove_background(
            &self,
            payload: &NativeBgRemovePayload,
        ) -> Result<NativeBgRemoveOutput, AppError> {
            self.handle
                .run_mobile_plugin("removeBackground", payload)
                .map_err(|e| AppError::MobileBridge(format!("native removeBackground failed: {e}")))
        }

        fn cancel_native_art(&self) -> Result<(), AppError> {
            self.handle
                .run_mobile_plugin::<serde_json::Value>("cancelNativeArt", serde_json::json!({}))
                .map(|_| ())
                .map_err(|e| AppError::MobileBridge(format!("native cancelNativeArt failed: {e}")))
        }
    }
}

/// Initializes the Tauri v2 mobile native plugin bridge.
///
/// - On Android: registers `com.forgeandfable.app.ForgeFableMobilePlugin`.
/// - On iOS: registers `init_plugin_forge_fable_mobile` Swift plugin entry point.
/// - On Desktop: registers a lightweight no-op plugin while keeping the shared `MobileBridgeHandle`.
pub fn init_mobile_plugin<R: Runtime>(bridge_handle: MobileBridgeHandle) -> TauriPlugin<R> {
    PluginBuilder::new(MOBILE_PLUGIN_NAME)
        .setup(move |_app, _api| {
            #[cfg(target_os = "android")]
            {
                let plugin_handle = _api
                    .register_android_plugin(ANDROID_PLUGIN_PACKAGE, ANDROID_PLUGIN_CLASS)?;
                bridge_handle
                    .attach_bridge(Arc::new(native_impl::TauriNativeMobileBridge::new(
                        plugin_handle,
                    )))
                    .map_err(|e| Box::new(e) as Box<dyn std::error::Error>)?;
            }

            #[cfg(target_os = "ios")]
            {
                // Registered via `tauri::ios_plugin_binding!(init_plugin_forge_fable_mobile)`
                // when compiling the Xcode mobile target.
                tauri::ios_plugin_binding!(init_plugin_forge_fable_mobile);
                let plugin_handle = _api.register_ios_plugin(init_plugin_forge_fable_mobile)?;
                bridge_handle
                    .attach_bridge(Arc::new(native_impl::TauriNativeMobileBridge::new(
                        plugin_handle,
                    )))
                    .map_err(|e| Box::new(e) as Box<dyn std::error::Error>)?;
            }

            #[cfg(not(mobile))]
            let _ = &bridge_handle;

            Ok(())
        })
        .build()
}

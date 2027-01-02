use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

use rpg_llm::CancellationToken;
use tokio::sync::{Mutex as AsyncMutex, OwnedMutexGuard};

use crate::art_bridge::{
    probe_art_backends_internal, ArtBackend, ArtBackendStatus, ArtJobKind, ArtRequest, ArtResult,
};
use crate::error::AppError;
use crate::hardware_profiler::detect_hardware_profile;
use crate::local_sd::generate_local_art_to_file;
use crate::mobile_bridge::{MobileBridgeHandle, NativeBgRemovePayload, NativeQnnArtPayload};
use crate::paths::AppPaths;
use crate::settings::{AppSettings, ImageArtSettings};
use crate::state::generate_id;

/// Low-RAM threshold below which `BgRemover` aggressively releases its LiteRT `CompiledModel`
/// after producing a cutout PNG so the reloaded LLM has maximum headroom.
const BG_REMOVER_RELEASE_RAM_THRESHOLD_MB: u64 = 4096;

#[cfg(test)]
pub(crate) struct ArbiterTestHooks {
    pub lifecycle_events: Mutex<Vec<&'static str>>,
    pub force_llm_resident: bool,
    pub forced_available_ram_mb: Option<u64>,
    pub fake_diffusion_delay_ms: u64,
    pub fake_sd_fallback_ready: bool,
}

#[cfg(test)]
impl ArbiterTestHooks {
    pub fn new(force_llm_resident: bool) -> Self {
        Self {
            lifecycle_events: Mutex::new(Vec::new()),
            force_llm_resident,
            forced_available_ram_mb: None,
            fake_diffusion_delay_ms: 0,
            fake_sd_fallback_ready: false,
        }
    }

    pub fn push(&self, event: &'static str) {
        if let Ok(mut guard) = self.lifecycle_events.lock() {
            guard.push(event);
        }
    }

    pub fn snapshot(&self) -> Vec<&'static str> {
        self.lifecycle_events
            .lock()
            .map(|g| g.clone())
            .unwrap_or_default()
    }
}

/// Snapshot of local LLM configuration captured before eviction so `RestoreLlmOnDrop`
/// can asynchronously reload weights onto `HTP0` once art buffers are freed.
#[cfg(feature = "local-llama")]
type RestoreSpec = Option<rpg_llm::LocalLlamaCppConfig>;
#[cfg(not(feature = "local-llama"))]
type RestoreSpec = Option<()>;

/// Single coordinator governing `HTP0` and large RAM allocations across LLM inference,
/// QNN / `stable-diffusion.cpp` image generation, and LiteRT background removal.
///
/// Guarantees:
/// - Single-model residency: LLM weights are evicted before diffusion runs.
/// - Diffusion teardown happens before LiteRT cutout executes.
/// - Rejected `SceneBackdrop` requests on `SdCppFallback` never lock or evict the LLM.
/// - LLM reload runs asynchronously via RAII drop guard (and cancels cleanly if a new job arrives).
#[derive(Clone)]
pub struct ComputeArbiter {
    arbiter_lock: Arc<AsyncMutex<()>>,
    next_token_id: Arc<AtomicU64>,
    art_cancel: Arc<Mutex<Option<(u64, CancellationToken)>>>,
    restore_cancel: Arc<Mutex<Option<(u64, CancellationToken)>>>,
    #[cfg(test)]
    test_hooks: Option<Arc<ArbiterTestHooks>>,
}

impl Default for ComputeArbiter {
    fn default() -> Self {
        Self::new()
    }
}

impl ComputeArbiter {
    pub fn new() -> Self {
        Self {
            arbiter_lock: Arc::new(AsyncMutex::new(())),
            next_token_id: Arc::new(AtomicU64::new(1)),
            art_cancel: Arc::new(Mutex::new(None)),
            restore_cancel: Arc::new(Mutex::new(None)),
            #[cfg(test)]
            test_hooks: None,
        }
    }

    #[cfg(test)]
    pub(crate) fn with_test_hooks(hooks: Arc<ArbiterTestHooks>) -> Self {
        Self {
            arbiter_lock: Arc::new(AsyncMutex::new(())),
            next_token_id: Arc::new(AtomicU64::new(1)),
            art_cancel: Arc::new(Mutex::new(None)),
            restore_cancel: Arc::new(Mutex::new(None)),
            test_hooks: Some(hooks),
        }
    }

    /// Signals any in-flight art job and pending background LLM restore to abort immediately.
    /// Non-blocking and safe to call from the UI/turn submit path.
    pub fn cancel_art_job(&self, mobile_bridge: &MobileBridgeHandle) {
        if let Ok(guard) = self.art_cancel.lock() {
            if let Some((_, ref token)) = *guard {
                token.cancel();
            }
        }
        if let Ok(guard) = self.restore_cancel.lock() {
            if let Some((_, ref token)) = *guard {
                token.cancel();
            }
        }
        mobile_bridge.cancel_native_art();
    }

    /// Preempts any in-flight art job / background restore and acquires exclusive `HTP0` access
    /// for a local LLM turn. Hold the returned guard until the LLM turn finishes.
    pub async fn acquire_for_llm_turn(
        &self,
        mobile_bridge: &MobileBridgeHandle,
    ) -> OwnedMutexGuard<()> {
        self.cancel_art_job(mobile_bridge);
        Arc::clone(&self.arbiter_lock).lock_owned().await
    }

    /// Executes an on-device art generation job under single-model memory arbitration.
    pub async fn execute_art_job(
        &self,
        req: ArtRequest,
        paths: &AppPaths,
        settings: &AppSettings,
        mobile_bridge: &MobileBridgeHandle,
    ) -> Result<ArtResult, AppError> {
        let started = Instant::now();
        let status = probe_art_backends_internal(paths, mobile_bridge);

        #[cfg(test)]
        let status = if let Some(ref hooks) = self.test_hooks {
            let mut s = status;
            if hooks.fake_sd_fallback_ready && !s.qnn_htp_ready {
                s.sd_cpp_ready = true;
                s.active_backend = Some(ArtBackend::SdCppFallback);
            }
            s
        } else {
            status
        };

        // Resolve target backend BEFORE locking or evicting the LLM.
        let backend = match status.active_backend {
            Some(b) => b,
            None => {
                return Err(AppError::ImageArt(
                    "No on-device art runtime is ready (neither QNN HTP packs nor libforge_sd runtime found)."
                        .into(),
                ));
            }
        };

        // Strictly reject automatic/manual SceneBackdrop on the fallback tier without disturbing LLM.
        if req.kind == ArtJobKind::SceneBackdrop && backend == ArtBackend::SdCppFallback {
            return Err(AppError::ImageArt(
                "Scene backdrops are disabled on the stable-diffusion.cpp fallback tier (flagship QNN HTP NPU required)."
                    .into(),
            ));
        }

        // Cancel any prior art job or pending async restore, register fresh token.
        self.cancel_art_job(mobile_bridge);
        let cancel_id = self.next_token_id.fetch_add(1, Ordering::Relaxed);
        let cancel_token = CancellationToken::new();
        {
            let mut guard = self
                .art_cancel
                .lock()
                .map_err(|_| AppError::LockPoisoned("compute_arbiter.art_cancel".into()))?;
            *guard = Some((cancel_id, cancel_token.clone()));
        }
        let _clear_cancel = ClearArtCancelOnDrop {
            slot: Arc::clone(&self.art_cancel),
            token_id: cancel_id,
        };

        // Acquire exclusive arbiter mutex (waits for any active LLM turn or prior teardown).
        let _arbiter_guard = tokio::select! {
            biased;
            _ = cancel_token.cancelled() => return Err(AppError::Cancelled),
            g = self.arbiter_lock.lock() => g,
        };

        if cancel_token.is_cancelled() {
            return Err(AppError::Cancelled);
        }

        // Check available RAM snapshot.
        let hw = detect_hardware_profile(
            &paths.models_dir,
            mobile_bridge.probe_native_hardware(),
            None,
        );
        let available_ram_mb = {
            #[cfg(test)]
            {
                self.test_hooks
                    .as_ref()
                    .and_then(|h| h.forced_available_ram_mb)
                    .unwrap_or(hw.available_ram_mb)
            }
            #[cfg(not(test))]
            {
                hw.available_ram_mb
            }
        };

        // Evict resident LLM BEFORE allocating diffusion buffers.
        let restore_spec = self.evict_llm_if_needed(settings);
        let _restore_guard = RestoreLlmOnDrop {
            restore_spec,
            arbiter_lock: Arc::clone(&self.arbiter_lock),
            next_token_id: Arc::clone(&self.next_token_id),
            restore_cancel: Arc::clone(&self.restore_cancel),
            #[cfg(test)]
            test_hooks: self.test_hooks.clone(),
        };

        if cancel_token.is_cancelled() {
            return Err(AppError::Cancelled);
        }

        let art_cache_dir = paths.cache_dir.join("art");
        std::fs::create_dir_all(&art_cache_dir)?;

        let job_id = generate_id(match req.kind {
            ArtJobKind::SceneBackdrop => "scene",
            ArtJobKind::NpcPortrait => "npc",
        });
        let raw_ext = match (req.kind, backend) {
            (ArtJobKind::SceneBackdrop, ArtBackend::QnnHtp) => "png",
            _ => "png",
        };
        let raw_output_path = art_cache_dir.join(format!("{job_id}.{raw_ext}"));
        let final_cutout_path = art_cache_dir.join(format!("{job_id}_cutout.png"));

        let prompt = req.prompt.trim().to_string();
        if prompt.is_empty() {
            return Err(AppError::InvalidInput("art prompt cannot be empty".into()));
        }
        let negative_prompt = if req.negative_prompt.trim().is_empty() {
            settings.image_art.negative_prompt.clone()
        } else {
            req.negative_prompt.clone()
        };

        let (width, height, steps) = normalize_art_dimensions(&req, backend);
        let seed = req.seed.unwrap_or_else(|| derive_seed(&prompt));

        // 1. Run diffusion inference (guaranteed to release its native buffers before returning).
        #[cfg(test)]
        if let Some(ref hooks) = self.test_hooks {
            hooks.push("diffusion");
            if hooks.fake_diffusion_delay_ms > 0 {
                tokio::select! {
                    biased;
                    _ = cancel_token.cancelled() => return Err(AppError::Cancelled),
                    _ = tokio::time::sleep(std::time::Duration::from_millis(hooks.fake_diffusion_delay_ms)) => {}
                }
            }
        }

        let generated_path = match backend {
            ArtBackend::QnnHtp => {
                let pack_dir = select_qnn_pack_dir(&status, &settings.image_art, &paths.models_dir)?;
                let payload = NativeQnnArtPayload {
                    kind: match req.kind {
                        ArtJobKind::SceneBackdrop => "scene_backdrop".to_string(),
                        ArtJobKind::NpcPortrait => "npc_portrait".to_string(),
                    },
                    pack_dir,
                    prompt: prompt.clone(),
                    negative_prompt: negative_prompt.clone(),
                    width,
                    height,
                    steps,
                    seed,
                    output_path: raw_output_path.to_string_lossy().to_string(),
                    output_format: raw_ext.to_string(),
                };
                let bridge = mobile_bridge.clone();
                let cancel_for_qnn = cancel_token.clone();
                let out = tokio::task::spawn_blocking(move || {
                    if cancel_for_qnn.is_cancelled() {
                        return Err(AppError::Cancelled);
                    }
                    bridge.run_qnn_art(&payload)
                })
                .await
                .map_err(|e| AppError::ImageArt(format!("QNN art worker failed: {e}")))??;
                PathBuf::from(out.file_path)
            }
            ArtBackend::SdCppFallback => {
                let sd_res = generate_local_art_to_file(
                    &settings.image_art,
                    &paths.models_dir,
                    &prompt,
                    &negative_prompt,
                    width,
                    height,
                    steps,
                    seed,
                    true,  // always enable VAE tiling on fallback tier
                    false, // arbiter already evicted LLM
                    &raw_output_path,
                    cancel_token.clone(),
                )
                .await;
                #[cfg(test)]
                let sd_res = match sd_res {
                    Ok(p) => Ok(p),
                    Err(e) if self.test_hooks.as_ref().is_some_and(|h| h.fake_sd_fallback_ready) => {
                        std::fs::write(&raw_output_path, b"\x89PNG\r\n\x1a\nfake")?;
                        let _ = e;
                        Ok(raw_output_path.clone())
                    }
                    Err(e) => Err(e),
                };
                sd_res?
            }
        };

        if cancel_token.is_cancelled() {
            let _ = std::fs::remove_file(&generated_path);
            return Err(AppError::Cancelled);
        }

        // 2. Post-processing cutout (ONLY runs after diffusion buffers are released).
        let mut final_path = generated_path;
        let mut cutout_applied = false;
        if req.remove_background && status.bg_remover_ready {
            #[cfg(test)]
            if let Some(ref hooks) = self.test_hooks {
                hooks.push("cutout");
            }
            let bg_model_path = paths.models_dir.join("ormbg.tflite");
            let bg_payload = NativeBgRemovePayload {
                input_path: final_path.to_string_lossy().to_string(),
                output_path: final_cutout_path.to_string_lossy().to_string(),
                model_path: if bg_model_path.exists() {
                    Some(bg_model_path.to_string_lossy().to_string())
                } else {
                    None
                },
                release_after: available_ram_mb > 0
                    && available_ram_mb < BG_REMOVER_RELEASE_RAM_THRESHOLD_MB,
            };
            let bridge = mobile_bridge.clone();
            let cancel_for_bg = cancel_token.clone();
            let bg_out = tokio::task::spawn_blocking(move || {
                if cancel_for_bg.is_cancelled() {
                    return Err(AppError::Cancelled);
                }
                bridge.remove_background(&bg_payload)
            })
            .await
            .map_err(|e| AppError::ImageArt(format!("background removal worker failed: {e}")))??;

            if cancel_token.is_cancelled() {
                let _ = std::fs::remove_file(&bg_out.file_path);
                return Err(AppError::Cancelled);
            }
            if bg_out.cutout_applied {
                // Clean up intermediate opaque render now that the transparent cutout exists.
                if Path::new(&bg_out.file_path) != final_path {
                    let _ = std::fs::remove_file(&final_path);
                }
                final_path = PathBuf::from(bg_out.file_path);
                cutout_applied = true;
            }
        }

        let duration_ms = started.elapsed().as_millis() as u64;
        Ok(ArtResult {
            file_path: final_path.to_string_lossy().to_string(),
            backend_used: backend,
            duration_ms,
            cutout_applied,
        })
    }

    fn evict_llm_if_needed(&self, settings: &AppSettings) -> RestoreSpec {
        #[cfg(test)]
        {
            if let Some(ref hooks) = self.test_hooks {
                if hooks.force_llm_resident {
                    hooks.push("evict_llm");
                    #[cfg(feature = "local-llama")]
                    {
                        let path = settings
                            .local_model_path
                            .clone()
                            .unwrap_or_else(|| "test_model.gguf".to_string());
                        return Some(rpg_llm::LocalLlamaCppConfig::new(path, settings.model.clone()));
                    }
                    #[cfg(not(feature = "local-llama"))]
                    {
                        return Some(());
                    }
                }
                return None;
            }
        }

        #[cfg(feature = "local-llama")]
        {
            let resident = rpg_llm::is_local_model_resident();
            let configured_local = matches!(
                settings.provider_kind,
                crate::settings::LlmProviderKind::LocalLlamaCpp
                    | crate::settings::LlmProviderKind::MobileNpu
            ) && settings
                .local_model_path
                .as_deref()
                .is_some_and(|p| Path::new(p).exists());

            if !resident && !configured_local {
                return None;
            }

            let restore_cfg = if configured_local {
                let path_str = settings.local_model_path.as_deref().unwrap_or_default();
                let effective_pref = match settings.provider_kind {
                    crate::settings::LlmProviderKind::MobileNpu
                        if settings.local_accelerator
                            == rpg_llm::LocalAcceleratorPreference::Auto =>
                    {
                        rpg_llm::LocalAcceleratorPreference::Npu
                    }
                    _ => settings.local_accelerator,
                };
                let mut cfg = rpg_llm::LocalLlamaCppConfig::new(path_str, settings.model.clone())
                    .with_accelerator_preference(effective_pref)
                    .with_gpu_layers_opt(settings.local_gpu_layers)
                    .with_timeout_secs(settings.timeout_secs);
                if let Ok(catalog) = crate::hardware_profiler::load_mobile_model_catalog() {
                    if let Some((_, spec)) =
                        crate::hardware_profiler::find_catalog_model(&catalog, &settings.model)
                    {
                        cfg = cfg.with_context_size(spec.recommended_ctx);
                    }
                }
                Some(cfg)
            } else {
                None
            };

            rpg_llm::clear_cached_local_model();
            restore_cfg
        }
        #[cfg(not(feature = "local-llama"))]
        {
            let _ = settings;
            None
        }
    }
}

struct ClearArtCancelOnDrop {
    slot: Arc<Mutex<Option<(u64, CancellationToken)>>>,
    token_id: u64,
}

impl Drop for ClearArtCancelOnDrop {
    fn drop(&mut self) {
        if let Ok(mut guard) = self.slot.lock() {
            if guard.as_ref().is_some_and(|(id, _)| *id == self.token_id) {
                *guard = None;
            }
        }
    }
}

struct RestoreLlmOnDrop {
    restore_spec: RestoreSpec,
    arbiter_lock: Arc<AsyncMutex<()>>,
    next_token_id: Arc<AtomicU64>,
    restore_cancel: Arc<Mutex<Option<(u64, CancellationToken)>>>,
    #[cfg(test)]
    test_hooks: Option<Arc<ArbiterTestHooks>>,
}

impl Drop for RestoreLlmOnDrop {
    fn drop(&mut self) {
        let Some(spec) = self.restore_spec.take() else {
            return;
        };

        #[cfg(test)]
        if let Some(ref hooks) = self.test_hooks {
            hooks.push("async_restore");
            let _ = spec;
            return;
        }

        #[cfg(feature = "local-llama")]
        {
            let token_id = self.next_token_id.fetch_add(1, Ordering::Relaxed);
            let token = CancellationToken::new();
            if let Ok(mut guard) = self.restore_cancel.lock() {
                *guard = Some((token_id, token.clone()));
            }
            let lock = Arc::clone(&self.arbiter_lock);
            let cancel_slot = Arc::clone(&self.restore_cancel);
            if let Ok(handle) = tokio::runtime::Handle::try_current() {
                handle.spawn(async move {
                    let _guard = tokio::select! {
                        biased;
                        _ = token.cancelled() => return,
                        g = lock.lock() => g,
                    };
                    if !token.is_cancelled() {
                        let spec_owned = spec.clone();
                        let tok_owned = token.clone();
                        let _ = tokio::task::spawn_blocking(move || {
                            rpg_llm::preload_local_model(&spec_owned, &tok_owned)
                        })
                        .await;
                    }
                    if let Ok(mut slot) = cancel_slot.lock() {
                        if slot.as_ref().is_some_and(|(id, _)| *id == token_id) {
                            *slot = None;
                        }
                    }
                });
            }
        }
        #[cfg(not(feature = "local-llama"))]
        {
            let _ = (spec, &self.arbiter_lock, &self.next_token_id, &self.restore_cancel);
        }
    }
}

fn normalize_art_dimensions(req: &ArtRequest, backend: ArtBackend) -> (u32, u32, u32) {
    let (def_w, def_h, def_steps) = match (req.kind, backend) {
        (ArtJobKind::SceneBackdrop, ArtBackend::QnnHtp) => (512, 384, 4),
        (ArtJobKind::NpcPortrait, ArtBackend::QnnHtp) => (512, 512, 4),
        (ArtJobKind::NpcPortrait, ArtBackend::SdCppFallback) => (512, 512, 4),
        (ArtJobKind::SceneBackdrop, ArtBackend::SdCppFallback) => (512, 384, 4),
    };
    let w = if req.width == 0 { def_w } else { req.width }.clamp(256, 1024);
    let h = if req.height == 0 { def_h } else { req.height }.clamp(256, 1024);
    let s = if req.steps == 0 { def_steps } else { req.steps }.clamp(1, 30);
    (w, h, s)
}

fn select_qnn_pack_dir(
    status: &ArtBackendStatus,
    img_cfg: &ImageArtSettings,
    models_dir: &Path,
) -> Result<String, AppError> {
    if let Some(ref configured) = img_cfg.local_model_path {
        let p = Path::new(configured);
        if p.is_dir() && p.join("manifest.json").exists() {
            return Ok(configured.clone());
        }
    }
    if let Some(first_pack) = status.installed_qnn_packs.first() {
        let p = Path::new(first_pack);
        if p.is_dir() {
            return Ok(first_pack.clone());
        }
        let joined = models_dir.join("qnn").join(first_pack);
        if joined.is_dir() {
            return Ok(joined.to_string_lossy().to_string());
        }
        return Ok(first_pack.clone());
    }
    Err(AppError::ImageArt(
        "No QNN diffusion pack is installed. Download an SD 1.5 QNN pack in Settings → Audio & Art."
            .into(),
    ))
}

fn derive_seed(prompt: &str) -> i64 {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(prompt.as_bytes());
    let mut arr = [0u8; 8];
    arr.copy_from_slice(&digest[..8]);
    (u64::from_le_bytes(arr) & 0x7FFF_FFFF) as i64
}

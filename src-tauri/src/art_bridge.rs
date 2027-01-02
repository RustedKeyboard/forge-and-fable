use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use tauri::State;

use crate::error::AppError;
use crate::hardware_profiler::{detect_hardware_profile, ModelInstallStatus};
use crate::local_sd::{
    inspect_image_model_install_status, load_local_image_model_catalog, probe_local_sd_runtime,
    LocalImageModelKind,
};
use crate::mobile_bridge::MobileBridgeHandle;
use crate::paths::AppPaths;
use crate::state::AppState;

/// Two-tier on-device art execution backends.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtBackend {
    QnnHtp,
    SdCppFallback,
}

/// Supported on-device art generation job kinds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArtJobKind {
    SceneBackdrop,
    NpcPortrait,
}

/// Backend-agnostic request contract for `generate_art`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtRequest {
    pub kind: ArtJobKind,
    pub prompt: String,
    #[serde(default)]
    pub negative_prompt: String,
    #[serde(default)]
    pub width: u32,
    #[serde(default)]
    pub height: u32,
    #[serde(default)]
    pub steps: u32,
    #[serde(default)]
    pub seed: Option<i64>,
    #[serde(default)]
    pub remove_background: bool,
}

/// Output metadata returned by `generate_art` (file resides in `$APPCACHE/art/`).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtResult {
    pub file_path: String,
    pub backend_used: ArtBackend,
    pub duration_ms: u64,
    pub cutout_applied: bool,
}

/// Live readiness report returned by `probe_art_backends`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArtBackendStatus {
    pub qnn_htp_ready: bool,
    pub detected_soc: String,
    pub is_flagship_soc: bool,
    pub installed_qnn_packs: Vec<String>,
    pub sd_cpp_ready: bool,
    pub bg_remover_ready: bool,
    pub active_backend: Option<ArtBackend>,
    pub auto_scene_allowed: bool,
    pub notes: Option<String>,
}

/// Matches flagship Snapdragon SoCs capable of running QNN HTP diffusion graphs
/// comfortably (`SM8850` / Snapdragon 8 Elite Gen 5, `SM8750` / Snapdragon 8 Elite).
pub fn is_flagship_soc_name(soc: &str) -> bool {
    let lower = soc.to_ascii_lowercase();
    lower.contains("sm8850")
        || lower.contains("sm8750")
        || lower.contains("snapdragon 8 elite")
}

/// Scans `<models_dir>/qnn/*` and embedded catalog `QnnPack` entries for complete packs.
pub fn discover_installed_qnn_packs(models_dir: &Path) -> Vec<String> {
    let mut found = Vec::new();
    if let Ok(catalog) = load_local_image_model_catalog() {
        for spec in catalog
            .models
            .into_iter()
            .filter(|m| m.kind == LocalImageModelKind::QnnPack)
        {
            if let ModelInstallStatus::Installed { file_path, .. } =
                inspect_image_model_install_status(models_dir, &spec)
            {
                if !found.contains(&file_path) {
                    found.push(file_path);
                }
            }
        }
    }

    let qnn_root = models_dir.join("qnn");
    if let Ok(entries) = std::fs::read_dir(&qnn_root) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() && p.join("manifest.json").exists() {
                let s = p.to_string_lossy().to_string();
                if !found.contains(&s) {
                    found.push(s);
                }
            }
        }
    }
    found
}

/// Probes QNN HTP packs, `libforge_sd` (`stable-diffusion.cpp`) fallback runtime, and
/// `ormbg.tflite` background-removal model availability without evicting the LLM.
pub fn probe_art_backends_internal(
    paths: &AppPaths,
    mobile_bridge: &MobileBridgeHandle,
) -> ArtBackendStatus {
    let models_dir_str = paths.models_dir.to_string_lossy().to_string();
    let native_art = mobile_bridge.probe_native_art(&models_dir_str);
    let hw = detect_hardware_profile(
        &paths.models_dir,
        mobile_bridge.probe_native_hardware(),
        None,
    );

    let detected_soc = native_art
        .as_ref()
        .and_then(|n| n.detected_soc.clone())
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| hw.soc_or_cpu.clone());
    let is_flagship_soc = is_flagship_soc_name(&detected_soc);

    let mut installed_qnn_packs = discover_installed_qnn_packs(&paths.models_dir);
    if let Some(ref native) = native_art {
        for pack in &native.installed_qnn_packs {
            if !pack.trim().is_empty() && !installed_qnn_packs.contains(pack) {
                installed_qnn_packs.push(pack.clone());
            }
        }
    }

    let qnn_htp_ready = native_art
        .as_ref()
        .is_some_and(|n| n.qnn_htp_ready)
        && is_flagship_soc
        && !installed_qnn_packs.is_empty();

    let sd_runtime = probe_local_sd_runtime(&paths.models_dir);
    let sd_cpp_ready = sd_runtime.available;

    let ormbg_on_disk = paths.models_dir.join("ormbg.tflite").is_file();
    let bg_remover_ready = native_art
        .as_ref()
        .is_some_and(|n| n.bg_remover_ready)
        || (cfg!(target_os = "android") && ormbg_on_disk);

    let active_backend = if qnn_htp_ready {
        Some(ArtBackend::QnnHtp)
    } else if sd_cpp_ready {
        Some(ArtBackend::SdCppFallback)
    } else {
        None
    };

    let auto_scene_allowed = active_backend == Some(ArtBackend::QnnHtp);

    let notes = native_art.and_then(|n| n.notes).or_else(|| {
        if qnn_htp_ready {
            Some("QNN HTP NPU art pipeline ready for fast between-turn scene backdrops and NPC portraits.".into())
        } else if sd_cpp_ready {
            Some("Using stable-diffusion.cpp fallback for manual NPC portraits only (auto between-turn scenes locked off).".into())
        } else if is_flagship_soc && installed_qnn_packs.is_empty() {
            Some("Flagship Snapdragon SoC detected — download a QNN SD 1.5 pack in Settings → Audio & Art to enable NPU art.".into())
        } else {
            Some("No on-device art runtime available yet. Download SD-Turbo or a QNN pack in Settings → Audio & Art.".into())
        }
    });

    ArtBackendStatus {
        qnn_htp_ready,
        detected_soc,
        is_flagship_soc,
        installed_qnn_packs,
        sd_cpp_ready,
        bg_remover_ready,
        active_backend,
        auto_scene_allowed,
        notes,
    }
}

/// Sanitizes an NPC/entity ID into a safe filename stem inside `$APPDATA/portraits/`.
pub fn sanitize_portrait_id(npc_id: &str) -> Result<String, AppError> {
    let sanitized: String = npc_id
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    if sanitized.is_empty() || sanitized.len() > 96 {
        return Err(AppError::InvalidInput(
            "npc_id must produce a 1..=96 character safe identifier".into(),
        ));
    }
    Ok(sanitized)
}

/// Copies a finalized cutout PNG from `$APPCACHE/art/` (or existing `$APPDATA/portraits/`)
/// into persistent `$APPDATA/portraits/<npc_id>.png`. Rejects path traversal outside those roots.
pub fn persist_npc_portrait_internal(
    paths: &AppPaths,
    source_path: &str,
    npc_id: &str,
) -> Result<String, AppError> {
    let safe_id = sanitize_portrait_id(npc_id)?;
    let src = PathBuf::from(source_path.trim());
    if !src.is_file() {
        return Err(AppError::InvalidInput(format!(
            "portrait source file does not exist: '{}'",
            src.display()
        )));
    }

    let canon_src = std::fs::canonicalize(&src)?;
    let canon_cache = std::fs::canonicalize(&paths.cache_dir)?;
    let canon_portraits = std::fs::canonicalize(&paths.portraits_dir)?;
    if !canon_src.starts_with(&canon_cache) && !canon_src.starts_with(&canon_portraits) {
        return Err(AppError::InvalidInput(
            "portrait source_path must reside inside the app cache or portraits directory".into(),
        ));
    }

    std::fs::create_dir_all(&paths.portraits_dir)?;
    let dst = paths.portraits_dir.join(format!("{safe_id}.png"));
    if canon_src != std::fs::canonicalize(&dst).unwrap_or_else(|_| dst.clone()) {
        std::fs::copy(&canon_src, &dst)?;
    }
    Ok(dst.to_string_lossy().to_string())
}

// ============================================================================
// Tauri IPC Commands
// ============================================================================

#[tauri::command]
pub fn probe_art_backends(state: State<'_, AppState>) -> ArtBackendStatus {
    probe_art_backends_internal(&state.paths, &state.mobile_bridge)
}

#[tauri::command]
pub async fn generate_art(
    state: State<'_, AppState>,
    req: ArtRequest,
) -> Result<ArtResult, String> {
    let settings = state.snapshot_settings().map_err(|e| e.to_string())?;
    state
        .compute_arbiter
        .execute_art_job(req, &state.paths, &settings, &state.mobile_bridge)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cancel_art_job(state: State<'_, AppState>) {
    state.compute_arbiter.cancel_art_job(&state.mobile_bridge);
}

#[tauri::command]
pub fn persist_npc_portrait(
    state: State<'_, AppState>,
    source_path: String,
    npc_id: String,
) -> Result<String, AppError> {
    persist_npc_portrait_internal(&state.paths, &source_path, &npc_id)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    use crate::compute_arbiter::{ArbiterTestHooks, ComputeArbiter};
    use crate::mobile_bridge::{
        MobilePlatformBridge, NativeArtProbeSnapshot, NativeBgRemoveOutput,
        NativeBgRemovePayload, NativeHardwareSnapshot, NativeQnnArtOutput, NativeQnnArtPayload,
    };
    use crate::settings::AppSettings;
    use crate::state::generate_id;

    struct MockQnnBridge {
        soc: String,
        qnn_ready: bool,
        bg_ready: bool,
        packs: Vec<String>,
        events: Arc<ArbiterTestHooks>,
    }

    impl MobilePlatformBridge for MockQnnBridge {
        fn bridge_name(&self) -> &'static str {
            "mock_qnn_bridge"
        }

        fn is_native_mobile(&self) -> bool {
            true
        }

        fn set_native_secret(&self, _: &str, _: &str, _: &str) -> Result<(), AppError> {
            Ok(())
        }

        fn get_native_secret(&self, _: &str, _: &str) -> Result<Option<String>, AppError> {
            Ok(None)
        }

        fn delete_native_secret(&self, _: &str, _: &str) -> Result<(), AppError> {
            Ok(())
        }

        fn probe_native_hardware(&self) -> Result<Option<NativeHardwareSnapshot>, AppError> {
            Ok(Some(NativeHardwareSnapshot {
                soc_name: Some(self.soc.clone()),
                available_ram_mb: Some(10_800),
                ..Default::default()
            }))
        }

        fn probe_native_art(
            &self,
            _models_dir: &str,
        ) -> Result<Option<NativeArtProbeSnapshot>, AppError> {
            Ok(Some(NativeArtProbeSnapshot {
                qnn_htp_ready: self.qnn_ready,
                detected_soc: Some(self.soc.clone()),
                installed_qnn_packs: self.packs.clone(),
                bg_remover_ready: self.bg_ready,
                bg_remover_path: None,
                available_ram_mb: Some(10_800),
                notes: None,
            }))
        }

        fn run_qnn_art(
            &self,
            payload: &NativeQnnArtPayload,
        ) -> Result<NativeQnnArtOutput, AppError> {
            std::fs::write(&payload.output_path, b"\x89PNG\r\n\x1a\nqnn")?;
            Ok(NativeQnnArtOutput {
                file_path: payload.output_path.clone(),
                backend_label: Some("qnn_htp".into()),
            })
        }

        fn remove_background(
            &self,
            payload: &NativeBgRemovePayload,
        ) -> Result<NativeBgRemoveOutput, AppError> {
            std::fs::write(&payload.output_path, b"\x89PNG\r\n\x1a\ncutout")?;
            Ok(NativeBgRemoveOutput {
                file_path: payload.output_path.clone(),
                cutout_applied: true,
            })
        }

        fn cancel_native_art(&self) -> Result<(), AppError> {
            self.events.push("cancel_native");
            Ok(())
        }
    }

    fn temp_paths(tag: &str) -> (AppPaths, PathBuf) {
        let dir = std::env::temp_dir().join(format!("ff_art_{tag}_{}", generate_id("d")));
        let paths = AppPaths::from_data_dir(dir.clone()).unwrap();
        (paths, dir)
    }

    #[test]
    fn probes_sm8850_qnn_htp_when_pack_installed() {
        let (paths, dir) = temp_paths("probe_sm8850");
        let pack_dir = paths.models_dir.join("qnn").join("qnn_sd15_litert_int8");
        std::fs::create_dir_all(&pack_dir).unwrap();
        std::fs::write(pack_dir.join("manifest.json"), "{}").unwrap();

        let hooks = Arc::new(ArbiterTestHooks::new(true));
        let bridge = MobileBridgeHandle::new();
        bridge
            .attach_bridge(Arc::new(MockQnnBridge {
                soc: "Qualcomm SM8850".into(),
                qnn_ready: true,
                bg_ready: true,
                packs: vec![pack_dir.to_string_lossy().to_string()],
                events: hooks,
            }))
            .unwrap();

        let status = probe_art_backends_internal(&paths, &bridge);
        assert!(status.is_flagship_soc);
        assert!(status.qnn_htp_ready);
        assert!(status.bg_remover_ready);
        assert!(status.auto_scene_allowed);
        assert_eq!(status.active_backend, Some(ArtBackend::QnnHtp));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn sd_cpp_fallback_rejects_scene_backdrop_without_evicting_llm() {
        let (paths, dir) = temp_paths("fallback_reject");
        let mut hooks = ArbiterTestHooks::new(true);
        hooks.fake_sd_fallback_ready = true;
        let hooks = Arc::new(hooks);
        let arbiter = ComputeArbiter::with_test_hooks(Arc::clone(&hooks));
        let bridge = MobileBridgeHandle::new();
        bridge
            .attach_bridge(Arc::new(MockQnnBridge {
                soc: "Qualcomm SM7475".into(),
                qnn_ready: false,
                bg_ready: false,
                packs: vec![],
                events: Arc::clone(&hooks),
            }))
            .unwrap();

        let err = arbiter
            .execute_art_job(
                ArtRequest {
                    kind: ArtJobKind::SceneBackdrop,
                    prompt: "stormy castle ruins".into(),
                    negative_prompt: String::new(),
                    width: 512,
                    height: 384,
                    steps: 4,
                    seed: Some(7),
                    remove_background: false,
                },
                &paths,
                &AppSettings::default(),
                &bridge,
            )
            .await
            .expect_err("fallback tier must reject SceneBackdrop");
        assert!(err.to_string().contains("fallback tier"));
        assert!(
            hooks.snapshot().is_empty(),
            "must never evict LLM when rejecting SceneBackdrop"
        );

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn arbiter_enforces_evict_diffusion_cutout_restore_order() {
        let (paths, dir) = temp_paths("order");
        let pack_dir = paths.models_dir.join("qnn").join("qnn_sd15_litert_int8");
        std::fs::create_dir_all(&pack_dir).unwrap();
        std::fs::write(pack_dir.join("manifest.json"), "{}").unwrap();

        let hooks = Arc::new(ArbiterTestHooks::new(true));
        let arbiter = ComputeArbiter::with_test_hooks(Arc::clone(&hooks));
        let bridge = MobileBridgeHandle::new();
        bridge
            .attach_bridge(Arc::new(MockQnnBridge {
                soc: "Snapdragon 8 Elite SM8750".into(),
                qnn_ready: true,
                bg_ready: true,
                packs: vec![pack_dir.to_string_lossy().to_string()],
                events: Arc::clone(&hooks),
            }))
            .unwrap();

        let res = arbiter
            .execute_art_job(
                ArtRequest {
                    kind: ArtJobKind::NpcPortrait,
                    prompt: "elven ranger bust".into(),
                    negative_prompt: String::new(),
                    width: 512,
                    height: 512,
                    steps: 4,
                    seed: Some(42),
                    remove_background: true,
                },
                &paths,
                &AppSettings::default(),
                &bridge,
            )
            .await
            .expect("portrait job should succeed");

        assert_eq!(res.backend_used, ArtBackend::QnnHtp);
        assert!(res.cutout_applied);
        assert!(Path::new(&res.file_path).exists());

        // Strict sequence: cancel prior -> evict LLM -> diffusion -> cutout -> async restore.
        let order = hooks.snapshot();
        assert_eq!(
            order,
            vec!["cancel_native", "evict_llm", "diffusion", "cutout", "async_restore"]
        );

        // Persisting cutout into $APPDATA/portraits/ works and blocks traversal.
        let persisted = persist_npc_portrait_internal(&paths, &res.file_path, "npc/elder_1")
            .expect("persist portrait should succeed");
        assert!(Path::new(&persisted).starts_with(&paths.portraits_dir));
        assert!(persist_npc_portrait_internal(&paths, "C:\\Windows\\System32\\cmd.exe", "bad").is_err());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[tokio::test]
    async fn mid_scene_cancel_aborts_and_unblocks_llm_turn() {
        let (paths, dir) = temp_paths("cancel_scene");
        let pack_dir = paths.models_dir.join("qnn").join("qnn_sd15_litert_int8");
        std::fs::create_dir_all(&pack_dir).unwrap();
        std::fs::write(pack_dir.join("manifest.json"), "{}").unwrap();

        let mut hooks = ArbiterTestHooks::new(true);
        hooks.fake_diffusion_delay_ms = 2000;
        let hooks = Arc::new(hooks);
        let arbiter = ComputeArbiter::with_test_hooks(Arc::clone(&hooks));
        let bridge = MobileBridgeHandle::new();
        bridge
            .attach_bridge(Arc::new(MockQnnBridge {
                soc: "SM8850".into(),
                qnn_ready: true,
                bg_ready: false,
                packs: vec![pack_dir.to_string_lossy().to_string()],
                events: Arc::clone(&hooks),
            }))
            .unwrap();

        let arbiter_bg = arbiter.clone();
        let bridge_bg = bridge.clone();
        let paths_bg = paths.clone();
        let handle = tokio::spawn(async move {
            arbiter_bg
                .execute_art_job(
                    ArtRequest {
                        kind: ArtJobKind::SceneBackdrop,
                        prompt: "misty harbor".into(),
                        negative_prompt: String::new(),
                        width: 512,
                        height: 384,
                        steps: 4,
                        seed: Some(9),
                        remove_background: false,
                    },
                    &paths_bg,
                    &AppSettings::default(),
                    &bridge_bg,
                )
                .await
        });

        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        let llm_guard = tokio::time::timeout(
            std::time::Duration::from_millis(500),
            arbiter.acquire_for_llm_turn(&bridge),
        )
        .await
        .expect("LLM turn must not hang after cancelling SceneBackdrop");
        drop(llm_guard);

        let art_err = handle.await.unwrap().expect_err("art job must abort");
        assert_eq!(art_err.code(), "cancelled");

        let _ = std::fs::remove_dir_all(&dir);
    }
}

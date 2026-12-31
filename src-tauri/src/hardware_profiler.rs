use std::path::{Path, PathBuf};

use rpg_llm::{LocalAcceleratorPreference, LocalRuntimeProbe};
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::mobile_bridge::NativeHardwareSnapshot;

/// Embedded pre-seeded mobile model catalog (`src-tauri/assets/mobile_models.json`).
const EMBEDDED_MOBILE_MODELS_JSON: &str = include_str!("../assets/mobile_models.json");

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MobileModelCatalog {
    pub schema_version: u32,
    pub updated_at: String,
    pub notes: String,
    pub tiers: Vec<HardwareTierSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareTierSpec {
    pub id: String,
    pub label: String,
    pub min_ram_gb: u32,
    pub recommended_ram_budget_pct: u32,
    pub complexity_note: String,
    pub models: Vec<MobileModelSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MobileModelSpec {
    pub id: String,
    pub rank: u32,
    pub name: String,
    pub repo: String,
    pub filename: String,
    pub download_url: String,
    pub format: String,
    pub quantization: String,
    pub runtime: String,
    pub approx_size_mb: u64,
    pub min_free_disk_mb: u64,
    pub recommended_ctx: u32,
    pub sha256: Option<String>,
    pub verify_from_hf_api: bool,
    pub strengths: String,
}

/// Sidecar metadata written alongside downloaded `.gguf` and `.gguf.part` files.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelDownloadMetadata {
    pub model_id: String,
    pub filename: String,
    pub expected_sha256: Option<String>,
    pub actual_sha256: Option<String>,
    pub total_bytes: Option<u64>,
    pub etag: Option<String>,
    pub verified: bool,
    pub completed_at: Option<i64>,
}

/// Live local installation state of a catalog model inside `<app_data_dir>/models`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ModelInstallStatus {
    NotDownloaded,
    Partial {
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    Installed {
        file_path: String,
        file_size_bytes: u64,
        verified_sha256: Option<String>,
        verified: bool,
    },
}

/// Detected device hardware profile used to classify memory tiers and verify disk headroom.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareProfile {
    pub platform: String,
    pub arch: String,
    pub is_mobile: bool,
    pub soc_or_cpu: String,
    pub cpu_cores: u32,
    pub total_ram_mb: u64,
    pub available_ram_mb: u64,
    pub free_disk_mb: u64,
    pub total_disk_mb: u64,
    pub models_dir: String,
    pub recommended_accelerator: String,
    pub os_version: Option<String>,
    pub low_memory_device: bool,
    pub detected_tier_id: String,
    pub ram_overridden: bool,
    pub npu_detected: bool,
    pub npu_vendor_or_name: Option<String>,
    pub npu_runtime_ready: bool,
    pub has_hexagon_rpc: bool,
    pub has_hexagon_skels: bool,
    pub hexagon_adsp_path_configured: bool,
    pub active_inference_backend: String,
    pub runtime_probe: LocalRuntimeProbe,
}

/// Live NPU/GPU/CPU verification report exposed directly via `get_local_runtime_diagnostics`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalRuntimeDiagnostics {
    pub configured_preference: LocalAcceleratorPreference,
    pub configured_gpu_layers: Option<u32>,
    pub hardware: HardwareProfile,
    pub is_npu_hardware_detected: bool,
    pub is_npu_runtime_ready: bool,
    pub is_using_npu: bool,
    pub is_using_gpu: bool,
    pub summary: String,
    pub next_steps: Option<String>,
}

/// Single catalog model enriched with hardware fit flags and local download status.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecommendedModelEntry {
    pub spec: MobileModelSpec,
    pub tier_id: String,
    pub fits_ram: bool,
    pub fits_disk: bool,
    pub install_status: ModelInstallStatus,
    pub is_active_local_model: bool,
}

/// Full tier listing enriched with local installation status.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnrichedTierView {
    pub id: String,
    pub label: String,
    pub min_ram_gb: u32,
    pub recommended_ram_budget_pct: u32,
    pub complexity_note: String,
    pub is_recommended_for_device: bool,
    pub models: Vec<RecommendedModelEntry>,
}

/// Top-level IPC payload combining Hardware Profile + "Top 3 Recommended" + all tiers.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareRecommendationReport {
    pub hardware: HardwareProfile,
    pub catalog_version: u32,
    pub catalog_updated_at: String,
    pub catalog_notes: String,
    pub recommended_tier_id: String,
    pub recommended_tier_label: String,
    pub complexity_note: String,
    pub low_ram_warning: Option<String>,
    pub recommended_models: Vec<RecommendedModelEntry>,
    pub all_tiers: Vec<EnrichedTierView>,
}

/// Strips accidental Markdown link syntax (`[label](https://...)`) from pre-seeded catalog URLs
/// and trims surrounding whitespace.
pub fn normalize_download_url(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.starts_with('[') && trimmed.ends_with(')') {
        if let Some(split_idx) = trimmed.find("](") {
            let inner = &trimmed[split_idx + 2..trimmed.len() - 1];
            let candidate = inner.trim();
            if candidate.starts_with("http://") || candidate.starts_with("https://") {
                return candidate.to_string();
            }
        }
    }
    trimmed.to_string()
}

/// Validates a model filename to prevent path traversal outside `models_dir`.
pub fn validate_model_filename(filename: &str) -> Result<&str, AppError> {
    let trimmed = filename.trim();
    if trimmed.is_empty()
        || trimmed.contains('/')
        || trimmed.contains('\\')
        || trimmed.contains("..")
        || trimmed.contains('\0')
    {
        return Err(AppError::InvalidInput(format!(
            "unsafe model filename '{filename}'"
        )));
    }
    Ok(trimmed)
}

pub fn model_final_path(models_dir: &Path, filename: &str) -> Result<PathBuf, AppError> {
    let safe = validate_model_filename(filename)?;
    Ok(models_dir.join(safe))
}

pub fn model_part_path(models_dir: &Path, filename: &str) -> Result<PathBuf, AppError> {
    let safe = validate_model_filename(filename)?;
    Ok(models_dir.join(format!("{safe}.part")))
}

pub fn model_meta_path(models_dir: &Path, filename: &str) -> Result<PathBuf, AppError> {
    let safe = validate_model_filename(filename)?;
    Ok(models_dir.join(format!("{safe}.meta.json")))
}

pub fn read_model_metadata(models_dir: &Path, filename: &str) -> Option<ModelDownloadMetadata> {
    let path = model_meta_path(models_dir, filename).ok()?;
    let raw = std::fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn write_model_metadata(
    models_dir: &Path,
    filename: &str,
    meta: &ModelDownloadMetadata,
) -> Result<(), AppError> {
    let path = model_meta_path(models_dir, filename)?;
    let json = serde_json::to_string_pretty(meta)?;
    std::fs::write(path, json)?;
    Ok(())
}

/// Loads and normalizes the embedded `src-tauri/assets/mobile_models.json` catalog.
pub fn load_mobile_model_catalog() -> Result<MobileModelCatalog, AppError> {
    let mut catalog: MobileModelCatalog = serde_json::from_str(EMBEDDED_MOBILE_MODELS_JSON)?;
    for tier in &mut catalog.tiers {
        tier.models.sort_by_key(|m| m.rank);
        for model in &mut tier.models {
            model.download_url = normalize_download_url(&model.download_url);
            if let Some(ref hash) = model.sha256 {
                let normalized = hash.trim().to_ascii_lowercase();
                model.sha256 = if normalized.is_empty() {
                    None
                } else {
                    Some(normalized)
                };
            }
        }
    }
    Ok(catalog)
}

/// Finds a model spec by its catalog `id` along with its owning tier ID.
pub fn find_catalog_model(
    catalog: &MobileModelCatalog,
    model_id: &str,
) -> Option<(String, MobileModelSpec)> {
    for tier in &catalog.tiers {
        if let Some(model) = tier.models.iter().find(|m| m.id == model_id) {
            return Some((tier.id.clone(), model.clone()));
        }
    }
    None
}

/// Classifies total RAM (in MB) into the highest matching catalog tier ID.
/// Uses slightly relaxed binary/OS-reserved thresholds (e.g., 11.2 GB reported on a 12 GB phone
/// classifies cleanly as `flagship`, 7.2 GB on an 8 GB phone classifies as `mid_range`, and
/// 5.3 GB on a 6 GB phone classifies as `entry`).
pub fn classify_ram_tier_id(total_ram_mb: u64) -> &'static str {
    if total_ram_mb >= 11_200 {
        "flagship"
    } else if total_ram_mb >= 7_200 {
        "mid_range"
    } else if total_ram_mb >= 5_300 {
        "entry"
    } else {
        "constrained"
    }
}

/// Inspects `<models_dir>` for installed or resumable partial files for `spec`.
pub fn inspect_model_install_status(models_dir: &Path, spec: &MobileModelSpec) -> ModelInstallStatus {
    let meta = read_model_metadata(models_dir, &spec.filename);
    if let Ok(final_path) = model_final_path(models_dir, &spec.filename) {
        if let Ok(stat) = std::fs::metadata(&final_path) {
            if stat.is_file() && stat.len() > 0 {
                return ModelInstallStatus::Installed {
                    file_path: final_path.to_string_lossy().to_string(),
                    file_size_bytes: stat.len(),
                    verified_sha256: meta
                        .as_ref()
                        .and_then(|m| m.actual_sha256.clone().or_else(|| m.expected_sha256.clone())),
                    verified: meta.as_ref().map(|m| m.verified).unwrap_or(false),
                };
            }
        }
    }

    if let Ok(part_path) = model_part_path(models_dir, &spec.filename) {
        if let Ok(stat) = std::fs::metadata(&part_path) {
            if stat.is_file() && stat.len() > 0 {
                return ModelInstallStatus::Partial {
                    downloaded_bytes: stat.len(),
                    total_bytes: meta.and_then(|m| m.total_bytes),
                };
            }
        }
    }

    ModelInstallStatus::NotDownloaded
}

/// Probes the live `llama.cpp` runtime for compiled-in & active NPU/GPU/CPU devices.
pub fn probe_local_runtime() -> LocalRuntimeProbe {
    #[cfg(feature = "local-llama")]
    {
        rpg_llm::probe_local_llama_runtime()
    }
    #[cfg(not(feature = "local-llama"))]
    {
        LocalRuntimeProbe::unavailable(
            "Binary was compiled without `--features local-llama`; on-device GGUF inference is unavailable.",
        )
    }
}

/// Probes current device RAM, SoC/CPU, storage, NPU hardware, and live `llama.cpp` runtime devices.
pub fn detect_hardware_profile(
    models_dir: &Path,
    native_override: Option<NativeHardwareSnapshot>,
    override_ram_gb: Option<u32>,
) -> HardwareProfile {
    let platform = std::env::consts::OS.to_string();
    let arch = std::env::consts::ARCH.to_string();
    let is_mobile = cfg!(any(target_os = "android", target_os = "ios"));
    let cpu_cores = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(4);

    let (os_total_ram_mb, os_avail_ram_mb) = probe_os_ram_mb();
    let (os_free_disk_mb, os_total_disk_mb) = probe_disk_space_mb(models_dir);
    let os_cpu = probe_cpu_or_soc_name();

    let native = native_override.unwrap_or_default();
    let runtime_probe = probe_local_runtime();

    let detected_total_ram_mb = native.total_ram_mb.unwrap_or(os_total_ram_mb);
    let (total_ram_mb, available_ram_mb, ram_overridden) = match override_ram_gb {
        Some(gb) if gb > 0 => {
            let mb = u64::from(gb) * 1024;
            (mb, (mb * 60) / 100, true)
        }
        _ => (
            detected_total_ram_mb,
            native.available_ram_mb.unwrap_or(os_avail_ram_mb),
            false,
        ),
    };

    let free_disk_mb = native.free_disk_mb.unwrap_or(os_free_disk_mb);
    let total_disk_mb = native.total_disk_mb.unwrap_or(os_total_disk_mb);
    let soc_or_cpu = native
        .soc_name
        .clone()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(os_cpu);

    let has_hexagon_rpc = native.has_hexagon_rpc.unwrap_or(false);
    let has_hexagon_skels = native.has_hexagon_skels.unwrap_or(false);
    let hexagon_adsp_path_configured = native.hexagon_adsp_path_configured.unwrap_or(false);

    let (os_npu_detected, os_npu_name) = probe_os_npu_hardware(&soc_or_cpu);
    let npu_detected = native
        .npu_detected
        .unwrap_or(os_npu_detected || has_hexagon_rpc || runtime_probe.npu_available);
    let npu_vendor_or_name = native
        .npu_name
        .filter(|s| !s.trim().is_empty())
        .or(os_npu_name)
        .or_else(|| {
            if runtime_probe.npu_available {
                runtime_probe.recommended_device_name.clone()
            } else {
                None
            }
        });
    let npu_runtime_ready = runtime_probe.npu_available;

    let recommended_accelerator = if runtime_probe.npu_available {
        let lower = runtime_probe.recommended_backend.to_ascii_lowercase();
        if lower.contains("htp") || lower.contains("hexagon") {
            "hexagon_npu".to_string()
        } else {
            "npu".to_string()
        }
    } else if runtime_probe.gpu_available {
        runtime_probe.recommended_backend.to_ascii_lowercase()
    } else {
        "cpu_fallback".to_string()
    };

    let active_inference_backend = if let Some(ref active) = runtime_probe.active_backend {
        if active.is_using_npu {
            format!(
                "NPU: {} ({} layers)",
                active.device_name, active.offloaded_layers
            )
        } else if active.is_using_gpu {
            format!(
                "GPU: {} ({} layers)",
                active.device_name, active.offloaded_layers
            )
        } else {
            format!("CPU ({}, 0 layers offloaded)", active.device_name)
        }
    } else if runtime_probe.npu_available {
        format!(
            "NPU Ready: {} (awaiting model load)",
            runtime_probe
                .recommended_device_name
                .as_deref()
                .unwrap_or(&runtime_probe.recommended_backend)
        )
    } else if runtime_probe.gpu_available {
        format!(
            "GPU Ready: {} (awaiting model load)",
            runtime_probe
                .recommended_device_name
                .as_deref()
                .unwrap_or(&runtime_probe.recommended_backend)
        )
    } else if runtime_probe.local_llama_compiled {
        "CPU Only (0 layers offloaded — no NPU/GPU backend compiled)".to_string()
    } else {
        "Local LLM Unavailable".to_string()
    };

    let low_memory_device = native
        .low_memory_device
        .unwrap_or_else(|| total_ram_mb > 0 && total_ram_mb < 5_300);

    let detected_tier_id = classify_ram_tier_id(total_ram_mb).to_string();

    HardwareProfile {
        platform,
        arch,
        is_mobile,
        soc_or_cpu,
        cpu_cores,
        total_ram_mb,
        available_ram_mb,
        free_disk_mb,
        total_disk_mb,
        models_dir: models_dir.to_string_lossy().to_string(),
        recommended_accelerator,
        os_version: native.os_version,
        low_memory_device,
        detected_tier_id,
        ram_overridden,
        npu_detected,
        npu_vendor_or_name,
        npu_runtime_ready,
        has_hexagon_rpc,
        has_hexagon_skels,
        hexagon_adsp_path_configured,
        active_inference_backend,
        runtime_probe,
    }
}

/// Builds a concise, verifiable diagnostics report answering whether the app is actively
/// using the NPU, GPU, or falling back to CPU—and what is needed if NPU hardware is idle.
pub fn build_local_runtime_diagnostics(
    hardware: HardwareProfile,
    configured_preference: LocalAcceleratorPreference,
    configured_gpu_layers: Option<u32>,
) -> LocalRuntimeDiagnostics {
    let is_npu_hardware_detected = hardware.npu_detected;
    let is_npu_runtime_ready = hardware.npu_runtime_ready;

    let (is_using_npu, is_using_gpu) = match &hardware.runtime_probe.active_backend {
        Some(active) => (active.is_using_npu, active.is_using_gpu),
        None => (
            is_npu_runtime_ready
                && configured_preference != LocalAcceleratorPreference::Cpu
                && configured_preference != LocalAcceleratorPreference::Gpu
                && configured_gpu_layers != Some(0),
            !is_npu_runtime_ready
                && hardware.runtime_probe.gpu_available
                && configured_preference != LocalAcceleratorPreference::Cpu
                && configured_gpu_layers != Some(0),
        ),
    };

    let (summary, next_steps) = if is_using_npu {
        (
            format!(
                "Verified: NPU acceleration is active ({}).",
                hardware.active_inference_backend
            ),
            None,
        )
    } else if is_npu_hardware_detected && !is_npu_runtime_ready {
        let npu_label = hardware
            .npu_vendor_or_name
            .as_deref()
            .unwrap_or("Hardware NPU");
        let steps = if hardware.platform == "android" {
            if !hardware.has_hexagon_skels {
                "Qualcomm Hexagon NPU hardware is present, but this APK does not bundle the ggml-hexagon HTP backend/skels (libggml-htp-v*.so). Build the Android APK with scripts/build-android-npu.ps1 (requires Qualcomm Hexagon SDK HEXAGON_SDK_ROOT for NPU and/or VULKAN_SDK for Adreno GPU)."
            } else {
                "Hexagon skels are bundled, but ggml-hexagon did not register an HTP device at runtime. Verify AndroidManifest.xml includes <uses-native-library android:name=\"libcdsprpc.so\" android:required=\"false\" /> and ADSP_LIBRARY_PATH is set."
            }
        } else {
            "NPU hardware was detected, but this build was compiled without a matching ggml NPU backend (e.g., GGML_HEXAGON=ON or GGML_OPENVINO=ON)."
        };
        (
            format!(
                "Not using NPU: {npu_label} detected, but active runtime is {}.",
                hardware.active_inference_backend
            ),
            Some(steps.to_string()),
        )
    } else if is_using_gpu {
        (
            format!(
                "Using GPU offload ({}); no NPU backend active.",
                hardware.active_inference_backend
            ),
            None,
        )
    } else {
        (
            format!(
                "Running on CPU ({}).",
                hardware.active_inference_backend
            ),
            Some(hardware.runtime_probe.diagnostic_note.clone()),
        )
    };

    LocalRuntimeDiagnostics {
        configured_preference,
        configured_gpu_layers,
        hardware,
        is_npu_hardware_detected,
        is_npu_runtime_ready,
        is_using_npu,
        is_using_gpu,
        summary,
        next_steps,
    }
}

/// Evaluates `catalog` against `hardware`, producing the "Top 3 Recommended" models for this
/// device plus enriched views of all catalog tiers.
pub fn build_hardware_recommendation_report(
    hardware: HardwareProfile,
    catalog: &MobileModelCatalog,
    models_dir: &Path,
    active_local_model_path: Option<&str>,
) -> Result<HardwareRecommendationReport, AppError> {
    let low_ram_warning = if hardware.detected_tier_id == "constrained" {
        Some(format!(
            "Detected {:.1} GB RAM (below 6 GB minimum for comfortable on-device GGUF inference). Showing Entry-tier models with conservative budgets — Cloud BYOK or LAN Ollama is strongly recommended.",
            hardware.total_ram_mb as f64 / 1024.0
        ))
    } else if hardware.free_disk_mb < 2_000 {
        Some(format!(
            "Only {} MB of free storage detected in models directory. Free up space before downloading quantized models.",
            hardware.free_disk_mb
        ))
    } else {
        None
    };

    let target_tier_id = if hardware.detected_tier_id == "constrained" {
        "entry"
    } else {
        hardware.detected_tier_id.as_str()
    };

    let recommended_tier = catalog
        .tiers
        .iter()
        .find(|t| t.id == target_tier_id)
        .or_else(|| catalog.tiers.last())
        .ok_or_else(|| AppError::Config("mobile_models.json contains no tiers".into()))?;

    let mut all_tiers = Vec::with_capacity(catalog.tiers.len());
    let mut recommended_models = Vec::new();

    for tier in &catalog.tiers {
        let is_rec = tier.id == recommended_tier.id;
        let ram_budget_mb =
            (hardware.total_ram_mb.saturating_mul(u64::from(tier.recommended_ram_budget_pct)))
                / 100;

        let mut enriched_models = Vec::with_capacity(tier.models.len());
        for spec in &tier.models {
            let install_status = inspect_model_install_status(models_dir, spec);
            let fits_ram = hardware.total_ram_mb == 0 || spec.approx_size_mb <= ram_budget_mb.max(1200);
            let fits_disk = match &install_status {
                ModelInstallStatus::Installed { .. } => true,
                ModelInstallStatus::Partial { downloaded_bytes, .. } => {
                    let already_mb = downloaded_bytes / (1024 * 1024);
                    hardware.free_disk_mb.saturating_add(already_mb) >= spec.min_free_disk_mb
                }
                ModelInstallStatus::NotDownloaded => hardware.free_disk_mb >= spec.min_free_disk_mb,
            };
            let is_active_local_model = match (&install_status, active_local_model_path) {
                (ModelInstallStatus::Installed { file_path, .. }, Some(active)) => {
                    Path::new(file_path) == Path::new(active)
                }
                _ => false,
            };

            let entry = RecommendedModelEntry {
                spec: spec.clone(),
                tier_id: tier.id.clone(),
                fits_ram,
                fits_disk,
                install_status,
                is_active_local_model,
            };
            if is_rec && recommended_models.len() < 3 {
                recommended_models.push(entry.clone());
            }
            enriched_models.push(entry);
        }

        all_tiers.push(EnrichedTierView {
            id: tier.id.clone(),
            label: tier.label.clone(),
            min_ram_gb: tier.min_ram_gb,
            recommended_ram_budget_pct: tier.recommended_ram_budget_pct,
            complexity_note: tier.complexity_note.clone(),
            is_recommended_for_device: is_rec,
            models: enriched_models,
        });
    }

    Ok(HardwareRecommendationReport {
        hardware,
        catalog_version: catalog.schema_version,
        catalog_updated_at: catalog.updated_at.clone(),
        catalog_notes: catalog.notes.clone(),
        recommended_tier_id: recommended_tier.id.clone(),
        recommended_tier_label: recommended_tier.label.clone(),
        complexity_note: recommended_tier.complexity_note.clone(),
        low_ram_warning,
        recommended_models,
        all_tiers,
    })
}

fn probe_os_npu_hardware(soc_or_cpu: &str) -> (bool, Option<String>) {
    let lower = soc_or_cpu.to_ascii_lowercase();
    #[cfg(target_os = "android")]
    {
        let has_cdsp = Path::new("/vendor/lib64/libcdsprpc.so").exists()
            || Path::new("/system/vendor/lib64/libcdsprpc.so").exists()
            || Path::new("/odm/lib64/libcdsprpc.so").exists();
        if has_cdsp
            || lower.contains("qualcomm")
            || lower.contains("snapdragon")
            || lower.contains("qti")
            || lower.contains("qcom")
            || lower.contains("sm8")
            || lower.contains("sm7")
        {
            return (true, Some(format!("Qualcomm Hexagon NPU ({soc_or_cpu})")));
        }
    }
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        if std::env::consts::ARCH == "aarch64" {
            return (true, Some("Apple Neural Engine".to_string()));
        }
    }
    #[cfg(target_os = "windows")]
    {
        if std::env::consts::ARCH == "aarch64"
            || lower.contains("snapdragon")
            || lower.contains("qualcomm")
        {
            return (true, Some("Qualcomm Hexagon NPU (Windows ARM64)".to_string()));
        }
    }
    (false, None)
}

// ============================================================================
// Platform-Native OS Probes (Zero External Crate Dependencies)
// ============================================================================

#[cfg(target_os = "windows")]
fn probe_os_ram_mb() -> (u64, u64) {
    #[repr(C)]
    struct MemoryStatusEx {
        dw_length: u32,
        dw_memory_load: u32,
        ull_total_phys: u64,
        ull_avail_phys: u64,
        ull_total_page_file: u64,
        ull_avail_page_file: u64,
        ull_total_virtual: u64,
        ull_avail_virtual: u64,
        ull_avail_extended_virtual: u64,
    }

    extern "system" {
        fn GlobalMemoryStatusEx(lp_buffer: *mut MemoryStatusEx) -> i32;
    }

    let mut status = MemoryStatusEx {
        dw_length: std::mem::size_of::<MemoryStatusEx>() as u32,
        dw_memory_load: 0,
        ull_total_phys: 0,
        ull_avail_phys: 0,
        ull_total_page_file: 0,
        ull_avail_page_file: 0,
        ull_total_virtual: 0,
        ull_avail_virtual: 0,
        ull_avail_extended_virtual: 0,
    };

    // SAFETY: `status` is properly initialized with `dw_length = size_of::<MemoryStatusEx>()`.
    let ok = unsafe { GlobalMemoryStatusEx(&mut status as *mut MemoryStatusEx) };
    if ok != 0 {
        (
            status.ull_total_phys / (1024 * 1024),
            status.ull_avail_phys / (1024 * 1024),
        )
    } else {
        (8192, 4096)
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn probe_os_ram_mb() -> (u64, u64) {
    let Ok(text) = std::fs::read_to_string("/proc/meminfo") else {
        return (8192, 4096);
    };
    let mut total_kb: u64 = 0;
    let mut avail_kb: u64 = 0;
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kb = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            avail_kb = rest
                .split_whitespace()
                .next()
                .and_then(|v| v.parse::<u64>().ok())
                .unwrap_or(0);
        }
    }
    if total_kb == 0 {
        return (8192, 4096);
    }
    let avail = if avail_kb > 0 { avail_kb } else { total_kb / 2 };
    (total_kb / 1024, avail / 1024)
}

#[cfg(any(target_os = "macos", target_os = "ios"))]
fn probe_os_ram_mb() -> (u64, u64) {
    let mut memsize: u64 = 0;
    let mut size = std::mem::size_of::<u64>();
    let mut mib = [libc::CTL_HW, libc::HW_MEMSIZE];
    // SAFETY: valid sysctl call querying 64-bit HW_MEMSIZE.
    let rc = unsafe {
        libc::sysctl(
            mib.as_mut_ptr(),
            2,
            (&mut memsize as *mut u64).cast(),
            &mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    if rc == 0 && memsize > 0 {
        let total_mb = memsize / (1024 * 1024);
        (total_mb, total_mb / 2)
    } else {
        (8192, 4096)
    }
}

#[cfg(not(any(
    target_os = "windows",
    target_os = "linux",
    target_os = "android",
    target_os = "macos",
    target_os = "ios"
)))]
fn probe_os_ram_mb() -> (u64, u64) {
    (8192, 4096)
}

#[cfg(target_os = "windows")]
fn probe_disk_space_mb(path: &Path) -> (u64, u64) {
    use std::os::windows::ffi::OsStrExt;

    extern "system" {
        fn GetDiskFreeSpaceExW(
            lp_directory_name: *const u16,
            lp_free_bytes_available_to_caller: *mut u64,
            lp_total_number_of_bytes: *mut u64,
            lp_total_number_of_free_bytes: *mut u64,
        ) -> i32;
    }

    let wide: Vec<u16> = path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut avail: u64 = 0;
    let mut total: u64 = 0;
    let mut free: u64 = 0;

    // SAFETY: `wide` is NUL-terminated UTF-16 and output pointers are valid stack locals.
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut avail as *mut u64,
            &mut total as *mut u64,
            &mut free as *mut u64,
        )
    };
    if ok != 0 {
        (avail / (1024 * 1024), total / (1024 * 1024))
    } else {
        (16_384, 65_536)
    }
}

#[cfg(unix)]
fn probe_disk_space_mb(path: &Path) -> (u64, u64) {
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;

    let Ok(c_path) = CString::new(path.as_os_str().as_bytes()) else {
        return (16_384, 65_536);
    };
    let mut stat: libc::statvfs = unsafe { std::mem::zeroed() };
    // SAFETY: `c_path` is NUL-terminated and `stat` is a valid zeroed `libc::statvfs`.
    let rc = unsafe { libc::statvfs(c_path.as_ptr(), &mut stat as *mut libc::statvfs) };
    if rc == 0 {
        let frsize = if stat.f_frsize > 0 {
            stat.f_frsize as u64
        } else {
            stat.f_bsize as u64
        };
        let avail_bytes = (stat.f_bavail as u64).saturating_mul(frsize);
        let total_bytes = (stat.f_blocks as u64).saturating_mul(frsize);
        (avail_bytes / (1024 * 1024), total_bytes / (1024 * 1024))
    } else {
        (16_384, 65_536)
    }
}

#[cfg(not(any(target_os = "windows", unix)))]
fn probe_disk_space_mb(_path: &Path) -> (u64, u64) {
    (16_384, 65_536)
}

fn probe_cpu_or_soc_name() -> String {
    #[cfg(target_os = "windows")]
    {
        if let Ok(ident) = std::env::var("PROCESSOR_IDENTIFIER") {
            let trimmed = ident.trim();
            if !trimmed.is_empty() {
                return trimmed.to_string();
            }
        }
        format!("Windows {} CPU", std::env::consts::ARCH)
    }

    #[cfg(any(target_os = "linux", target_os = "android"))]
    {
        if let Ok(cpuinfo) = std::fs::read_to_string("/proc/cpuinfo") {
            for prefix in ["Hardware", "model name", "Processor"] {
                for line in cpuinfo.lines() {
                    if let Some(rest) = line.strip_prefix(prefix) {
                        if let Some((_, val)) = rest.split_once(':') {
                            let name = val.trim();
                            if !name.is_empty() {
                                return name.to_string();
                            }
                        }
                    }
                }
            }
        }
        format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
    }

    #[cfg(any(target_os = "macos", target_os = "ios"))]
    {
        if std::env::consts::ARCH == "aarch64" {
            return "Apple Silicon (arm64)".to_string();
        }
        format!("Apple {}", std::env::consts::ARCH)
    }

    #[cfg(not(any(
        target_os = "windows",
        target_os = "linux",
        target_os = "android",
        target_os = "macos",
        target_os = "ios"
    )))]
    {
        format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
    }
}

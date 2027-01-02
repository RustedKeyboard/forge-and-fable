use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_float, c_int};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use rpg_llm::CancellationToken;
use serde::{Deserialize, Serialize};

use crate::error::AppError;
use crate::hardware_profiler::{
    inspect_model_install_status, normalize_download_url, HardwareProfile, MobileModelSpec,
    ModelInstallStatus,
};
use crate::settings::ImageArtSettings;

/// Embedded curated local Stable Diffusion / TAESD catalog (`src-tauri/assets/mobile_image_models.json`).
const EMBEDDED_IMAGE_MODELS_JSON: &str = include_str!("../assets/mobile_image_models.json");

pub const EXPECTED_SD_ABI_VERSION: u32 = 1;

#[cfg(target_os = "windows")]
pub const FORGE_SD_LIB_FILENAME: &str = "forge_sd.dll";
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub const FORGE_SD_LIB_FILENAME: &str = "libforge_sd.dylib";
#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "ios")))]
pub const FORGE_SD_LIB_FILENAME: &str = "libforge_sd.so";

static LOCAL_SD_LOCK: OnceLock<Mutex<()>> = OnceLock::new();

fn local_sd_lock() -> &'static Mutex<()> {
    LOCAL_SD_LOCK.get_or_init(|| Mutex::new(()))
}

// ============================================================================
// Curated On-Device Diffusion Model Catalog
// ============================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LocalImageModelKind {
    Checkpoint,
    Taesd,
    BgRemover,
    QnnPack,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PackFileSpec {
    pub filename: String,
    pub download_url: String,
    #[serde(default)]
    pub sha256: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalImageModelCatalog {
    pub schema_version: u32,
    pub updated_at: String,
    pub notes: String,
    pub models: Vec<LocalImageModelSpec>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalImageModelSpec {
    pub id: String,
    pub rank: u32,
    pub kind: LocalImageModelKind,
    pub name: String,
    pub repo: String,
    pub filename: String,
    pub download_url: String,
    pub format: String,
    pub quantization: String,
    pub runtime: String,
    pub approx_size_mb: u64,
    pub min_free_disk_mb: u64,
    pub min_ram_gb: u32,
    pub recommended_width: u32,
    pub recommended_height: u32,
    pub recommended_steps: u32,
    pub recommended_cfg_scale: f32,
    pub recommended_sampler: String,
    pub sha256: Option<String>,
    pub verify_from_hf_api: bool,
    pub strengths: String,
    #[serde(default)]
    pub target_subdir: Option<String>,
    #[serde(default)]
    pub pack_files: Vec<PackFileSpec>,
}

impl LocalImageModelSpec {
    /// Adapts this diffusion model spec into `MobileModelSpec` so it reuses the exact same
    /// resumable HTTP `Range` + streaming SHA-256 + Android keep-awake downloader.
    pub fn to_mobile_download_spec(&self) -> MobileModelSpec {
        MobileModelSpec {
            id: self.id.clone(),
            rank: self.rank,
            name: self.name.clone(),
            repo: self.repo.clone(),
            filename: self.filename.clone(),
            download_url: normalize_download_url(&self.download_url),
            format: self.format.clone(),
            quantization: self.quantization.clone(),
            runtime: self.runtime.clone(),
            approx_size_mb: self.approx_size_mb,
            min_free_disk_mb: self.min_free_disk_mb,
            recommended_ctx: self.recommended_width,
            sha256: self.sha256.clone(),
            verify_from_hf_api: self.verify_from_hf_api,
            strengths: self.strengths.clone(),
        }
    }

    /// Resolves the pack directory for multi-file `QnnPack` entries under `models_dir`.
    pub fn resolve_pack_dir(&self, models_dir: &Path) -> PathBuf {
        if let Some(ref sub) = self.target_subdir {
            let clean = sub.trim().trim_matches(['/', '\\']);
            if !clean.is_empty() && !clean.contains("..") {
                return models_dir.join(clean);
            }
        }
        models_dir.join("qnn").join(&self.id)
    }

    /// Builds a `MobileModelSpec` targeting one component file inside a multi-file `QnnPack`.
    pub fn file_download_spec(&self, file: &PackFileSpec, idx: usize) -> MobileModelSpec {
        MobileModelSpec {
            id: format!("{}::{}", self.id, file.filename),
            rank: idx as u32 + 1,
            name: format!("{} ({})", self.name, file.filename),
            repo: infer_hf_repo_from_url(&file.download_url).unwrap_or_else(|| self.repo.clone()),
            filename: file.filename.clone(),
            download_url: normalize_download_url(&file.download_url),
            format: self.format.clone(),
            quantization: self.quantization.clone(),
            runtime: self.runtime.clone(),
            approx_size_mb: self.approx_size_mb,
            min_free_disk_mb: self.min_free_disk_mb,
            recommended_ctx: self.recommended_width,
            sha256: file.sha256.clone(),
            verify_from_hf_api: self.verify_from_hf_api,
            strengths: self.strengths.clone(),
        }
    }
}

fn infer_hf_repo_from_url(url: &str) -> Option<String> {
    let rest = url.trim().strip_prefix("https://huggingface.co/")?;
    let mut parts = rest.split('/');
    let owner = parts.next()?;
    let repo = parts.next()?;
    if owner.is_empty() || repo.is_empty() {
        None
    } else {
        Some(format!("{owner}/{repo}"))
    }
}

/// Inspects install state for either a single-file image artifact (`Checkpoint`, `Taesd`, `BgRemover`)
/// or a multi-file `QnnPack` directory containing `pack_files` + `manifest.json`.
pub fn inspect_image_model_install_status(
    models_dir: &Path,
    spec: &LocalImageModelSpec,
) -> ModelInstallStatus {
    if spec.pack_files.is_empty() {
        return inspect_model_install_status(models_dir, &spec.to_mobile_download_spec());
    }

    let pack_dir = spec.resolve_pack_dir(models_dir);
    let mut installed_count = 0usize;
    let mut total_installed_bytes = 0u64;
    let mut partial_bytes = 0u64;
    let mut all_verified = true;

    for (idx, pf) in spec.pack_files.iter().enumerate() {
        let dl_spec = spec.file_download_spec(pf, idx);
        match inspect_model_install_status(&pack_dir, &dl_spec) {
            ModelInstallStatus::Installed {
                file_size_bytes,
                verified,
                ..
            } => {
                installed_count += 1;
                total_installed_bytes = total_installed_bytes.saturating_add(file_size_bytes);
                all_verified &= verified;
            }
            ModelInstallStatus::Partial {
                downloaded_bytes, ..
            } => {
                partial_bytes = partial_bytes.saturating_add(downloaded_bytes);
            }
            ModelInstallStatus::NotDownloaded => {}
        }
    }

    if installed_count == spec.pack_files.len() {
        ModelInstallStatus::Installed {
            file_path: pack_dir.to_string_lossy().to_string(),
            file_size_bytes: total_installed_bytes,
            verified_sha256: None,
            verified: all_verified,
        }
    } else if installed_count > 0 || partial_bytes > 0 {
        ModelInstallStatus::Partial {
            downloaded_bytes: total_installed_bytes.saturating_add(partial_bytes),
            total_bytes: Some(spec.approx_size_mb.saturating_mul(1024 * 1024)),
        }
    } else {
        ModelInstallStatus::NotDownloaded
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalSdRuntimeStatus {
    pub available: bool,
    pub library_name: String,
    pub library_path: Option<String>,
    pub backend_info: Option<String>,
    pub abi_version: Option<u32>,
    pub hint: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalImageModelEntry {
    pub spec: LocalImageModelSpec,
    pub fits_ram: bool,
    pub fits_disk: bool,
    pub install_status: ModelInstallStatus,
    pub is_active: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LocalImageModelsReport {
    pub runtime: LocalSdRuntimeStatus,
    pub hardware: HardwareProfile,
    pub catalog_version: u32,
    pub catalog_updated_at: String,
    pub catalog_notes: String,
    pub ram_guidance: String,
    pub models: Vec<LocalImageModelEntry>,
}

pub fn load_local_image_model_catalog() -> Result<LocalImageModelCatalog, AppError> {
    let mut catalog: LocalImageModelCatalog = serde_json::from_str(EMBEDDED_IMAGE_MODELS_JSON)?;
    catalog.models.sort_by_key(|m| m.rank);
    for model in &mut catalog.models {
        model.download_url = normalize_download_url(&model.download_url);
        if let Some(ref hash) = model.sha256 {
            let normalized = hash.trim().to_ascii_lowercase();
            model.sha256 = if normalized.is_empty() {
                None
            } else {
                Some(normalized)
            };
        }
        for pf in &mut model.pack_files {
            pf.download_url = normalize_download_url(&pf.download_url);
            if let Some(ref hash) = pf.sha256 {
                let normalized = hash.trim().to_ascii_lowercase();
                pf.sha256 = if normalized.is_empty() {
                    None
                } else {
                    Some(normalized)
                };
            }
        }
    }
    Ok(catalog)
}

pub fn find_local_image_model(
    catalog: &LocalImageModelCatalog,
    model_id: &str,
) -> Option<LocalImageModelSpec> {
    catalog.models.iter().find(|m| m.id == model_id).cloned()
}

pub fn build_local_image_models_report(
    hardware: HardwareProfile,
    models_dir: &Path,
    active_checkpoint_path: Option<&str>,
    active_taesd_path: Option<&str>,
) -> Result<LocalImageModelsReport, AppError> {
    let catalog = load_local_image_model_catalog()?;
    let runtime = probe_local_sd_runtime(models_dir);

    let ram_guidance = if hardware.total_ram_mb >= 11_200 {
        "Flagship RAM (12GB+): Supports SD-Turbo Q8_0 or Q4_0 + TAESD smoothly. Cached LLM is still evicted cleanly on tight available memory.".to_string()
    } else if hardware.total_ram_mb >= 7_200 {
        "Mid-Range RAM (8GB): Recommended to use SD-Turbo Q4_0 + TAESD (512x384, 4 steps) with LLM eviction & VAE tiling enabled.".to_string()
    } else {
        "Tight RAM (<8GB): Local diffusion may trigger Android's Low Memory Killer. Use SD-Turbo Q4_0 + TAESD at 512x384 with LLM eviction enabled, or keep Offline Modular Visuals.".to_string()
    };

    let mut models = Vec::with_capacity(catalog.models.len());
    for spec in catalog.models {
        let install_status = inspect_image_model_install_status(models_dir, &spec);

        let min_ram_mb = u64::from(spec.min_ram_gb)
            .saturating_mul(1024)
            .saturating_sub(900);
        let fits_ram = hardware.total_ram_mb == 0 || hardware.total_ram_mb >= min_ram_mb;
        let fits_disk = match &install_status {
            ModelInstallStatus::Installed { .. } => true,
            ModelInstallStatus::Partial {
                downloaded_bytes, ..
            } => {
                let already_mb = downloaded_bytes / (1024 * 1024);
                hardware.free_disk_mb.saturating_add(already_mb) >= spec.min_free_disk_mb
            }
            ModelInstallStatus::NotDownloaded => hardware.free_disk_mb >= spec.min_free_disk_mb,
        };

        let is_active = match (spec.kind, &install_status) {
            (LocalImageModelKind::Checkpoint, ModelInstallStatus::Installed { file_path, .. }) => {
                active_checkpoint_path.is_some_and(|active| Path::new(file_path) == Path::new(active))
            }
            (LocalImageModelKind::Taesd, ModelInstallStatus::Installed { file_path, .. }) => {
                active_taesd_path.is_some_and(|active| Path::new(file_path) == Path::new(active))
            }
            (LocalImageModelKind::BgRemover, ModelInstallStatus::Installed { .. }) => true,
            (LocalImageModelKind::QnnPack, ModelInstallStatus::Installed { file_path, .. }) => {
                active_checkpoint_path.is_some_and(|active| Path::new(file_path) == Path::new(active))
            }
            _ => false,
        };

        models.push(LocalImageModelEntry {
            spec,
            fits_ram,
            fits_disk,
            install_status,
            is_active,
        });
    }

    Ok(LocalImageModelsReport {
        runtime,
        hardware,
        catalog_version: catalog.schema_version,
        catalog_updated_at: catalog.updated_at,
        catalog_notes: catalog.notes,
        ram_guidance,
        models,
    })
}

// ============================================================================
// C ABI Mirror for Isolated `libforge_sd.so` / `forge_sd.dll`
// ============================================================================

#[repr(C)]
struct ForgeSdGenerateRequest {
    model_path: *const c_char,
    taesd_path: *const c_char,
    prompt: *const c_char,
    negative_prompt: *const c_char,
    width: i32,
    height: i32,
    steps: i32,
    cfg_scale: c_float,
    seed: i64,
    n_threads: i32,
    vae_tiling: c_int,
    sample_method: c_int,
}

#[repr(C)]
struct ForgeSdResult {
    width: u32,
    height: u32,
    channels: u32,
    data: *mut u8,
    error_message: *mut c_char,
}

type AbiVersionFn = unsafe extern "C" fn() -> u32;
type BackendInfoFn = unsafe extern "C" fn() -> *const c_char;
type GenerateFn = unsafe extern "C" fn(*const ForgeSdGenerateRequest) -> ForgeSdResult;
type FreeResultFn = unsafe extern "C" fn(ForgeSdResult);

struct LoadedSdLibrary {
    lib: libloading::Library,
    resolved_path: String,
    abi_version: u32,
    backend_info: String,
}

fn candidate_library_paths_with_env(
    models_dir: &Path,
    explicit_lib_path: Option<&str>,
    native_lib_dir: Option<&str>,
    adsp_library_path: Option<&str>,
) -> Vec<PathBuf> {
    let mut candidates = Vec::new();
    let mut push_unique = |p: PathBuf| {
        if !candidates.contains(&p) {
            candidates.push(p);
        }
    };

    if let Some(raw) = explicit_lib_path {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            push_unique(PathBuf::from(trimmed));
        }
    }
    if let Some(raw) = native_lib_dir {
        let trimmed = raw.trim();
        if !trimmed.is_empty() {
            push_unique(PathBuf::from(trimmed).join(FORGE_SD_LIB_FILENAME));
        }
    }
    if let Some(raw) = adsp_library_path {
        for seg in raw.split([';', ':']) {
            let trimmed = seg.trim();
            if !trimmed.is_empty() {
                push_unique(PathBuf::from(trimmed).join(FORGE_SD_LIB_FILENAME));
                break;
            }
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            push_unique(dir.join(FORGE_SD_LIB_FILENAME));
            push_unique(dir.join("native").join(FORGE_SD_LIB_FILENAME));
        }
    }
    push_unique(models_dir.join(FORGE_SD_LIB_FILENAME));
    // Fallback to OS / Android APK nativeLibraryDir search path (e.g. `dlopen("libforge_sd.so")`).
    push_unique(PathBuf::from(FORGE_SD_LIB_FILENAME));
    candidates
}

fn candidate_library_paths(models_dir: &Path) -> Vec<PathBuf> {
    let explicit = std::env::var("FORGE_SD_LIB_PATH").ok();
    let native_dir = std::env::var("FORGE_SD_NATIVE_LIB_DIR").ok();
    let adsp_path = std::env::var("ADSP_LIBRARY_PATH").ok();
    candidate_library_paths_with_env(
        models_dir,
        explicit.as_deref(),
        native_dir.as_deref(),
        adsp_path.as_deref(),
    )
}

/// Opens the isolated `libforge_sd` dynamic library using `RTLD_LOCAL` on Unix/Android so its
/// internal `ggml` symbols can never collide with `llama-cpp-2`.
unsafe fn open_isolated_library(path: &Path) -> Result<libloading::Library, libloading::Error> {
    #[cfg(unix)]
    {
        // RTLD_NOW | RTLD_LOCAL keeps every internal ggml symbol isolated inside libforge_sd.so.
        let flags = libc::RTLD_NOW | libc::RTLD_LOCAL;
        let unix_lib = libloading::os::unix::Library::open(Some(path), flags)?;
        Ok(libloading::Library::from(unix_lib))
    }
    #[cfg(not(unix))]
    {
        libloading::Library::new(path)
    }
}

fn try_load_sd_library(models_dir: &Path) -> Result<LoadedSdLibrary, String> {
    let candidates = candidate_library_paths(models_dir);
    let mut last_err = String::from("no candidate paths attempted");

    for candidate in candidates {
        // For explicit filesystem paths (with a parent directory), skip missing files quietly.
        if candidate.parent().is_some_and(|p| !p.as_os_str().is_empty()) && !candidate.exists() {
            continue;
        }
        // SAFETY: We immediately validate `forge_sd_abi_version()` before invoking any generation call.
        match unsafe { open_isolated_library(&candidate) } {
            Ok(lib) => {
                let abi_version = unsafe {
                    let sym: libloading::Symbol<'_, AbiVersionFn> = match lib
                        .get(b"forge_sd_abi_version\0")
                    {
                        Ok(s) => s,
                        Err(e) => {
                            last_err = format!(
                                "'{}' missing forge_sd_abi_version symbol: {e}",
                                candidate.display()
                            );
                            continue;
                        }
                    };
                    sym()
                };
                if abi_version != EXPECTED_SD_ABI_VERSION {
                    last_err = format!(
                        "'{}' ABI version mismatch (expected {}, got {abi_version})",
                        candidate.display(),
                        EXPECTED_SD_ABI_VERSION
                    );
                    continue;
                }
                let backend_info = unsafe {
                    lib.get::<BackendInfoFn>(b"forge_sd_backend_info\0")
                        .ok()
                        .and_then(|sym| {
                            let ptr = sym();
                            if ptr.is_null() {
                                None
                            } else {
                                Some(CStr::from_ptr(ptr).to_string_lossy().into_owned())
                            }
                        })
                        .unwrap_or_else(|| "stable-diffusion.cpp".to_string())
                };
                return Ok(LoadedSdLibrary {
                    lib,
                    resolved_path: candidate.to_string_lossy().to_string(),
                    abi_version,
                    backend_info,
                });
            }
            Err(err) => {
                last_err = format!("'{}': {err}", candidate.display());
            }
        }
    }

    Err(last_err)
}

/// Probes whether the isolated `libforge_sd` native library is present and loadable.
pub fn probe_local_sd_runtime(models_dir: &Path) -> LocalSdRuntimeStatus {
    match try_load_sd_library(models_dir) {
        Ok(loaded) => LocalSdRuntimeStatus {
            available: true,
            library_name: FORGE_SD_LIB_FILENAME.to_string(),
            library_path: Some(loaded.resolved_path),
            backend_info: Some(loaded.backend_info),
            abi_version: Some(loaded.abi_version),
            hint: "Isolated stable-diffusion.cpp runtime is bundled and ready for offline scene painting."
                .to_string(),
        },
        Err(err) => LocalSdRuntimeStatus {
            available: false,
            library_name: FORGE_SD_LIB_FILENAME.to_string(),
            library_path: None,
            backend_info: None,
            abi_version: None,
            hint: format!(
                "Native runtime '{}' not found ({err}). Build it with scripts/build-sd-bridge.ps1 and bundle it into Android jniLibs/arm64-v8a or place it beside the desktop executable.",
                FORGE_SD_LIB_FILENAME
            ),
        },
    }
}

/// Encodes raw 8-bit RGB or RGBA pixel buffers into a compressed PNG byte vector.
pub fn encode_rgb_to_png(
    width: u32,
    height: u32,
    channels: u32,
    pixels: &[u8],
) -> Result<Vec<u8>, AppError> {
    if width == 0 || height == 0 {
        return Err(AppError::ImageArt(
            "local SD produced an image with zero dimension".into(),
        ));
    }
    let color_type = match channels {
        3 => png::ColorType::Rgb,
        4 => png::ColorType::Rgba,
        other => {
            return Err(AppError::ImageArt(format!(
                "unsupported local SD channel count {other} (expected 3 RGB or 4 RGBA)"
            )));
        }
    };
    let expected_len = (width as usize)
        .checked_mul(height as usize)
        .and_then(|n| n.checked_mul(channels as usize))
        .ok_or_else(|| AppError::ImageArt("local SD image buffer size overflow".into()))?;
    if pixels.len() < expected_len {
        return Err(AppError::ImageArt(format!(
            "local SD returned truncated pixel buffer ({} < {expected_len})",
            pixels.len()
        )));
    }

    let mut out = Vec::with_capacity(expected_len / 4);
    {
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(color_type);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| AppError::ImageArt(format!("PNG header encode failed: {e}")))?;
        writer
            .write_image_data(&pixels[..expected_len])
            .map_err(|e| AppError::ImageArt(format!("PNG pixel encode failed: {e}")))?;
    }
    Ok(out)
}

fn round_to_multiple_of_64(val: u32) -> i32 {
    let clamped = val.clamp(256, 1536);
    (((clamped + 32) / 64) * 64).clamp(256, 1536) as i32
}

fn resolve_sd_threads() -> i32 {
    let cores = std::thread::available_parallelism()
        .map(|n| n.get() as u32)
        .unwrap_or(4);
    if cfg!(any(target_os = "android", target_os = "ios")) {
        // Favor big/performance cores on mobile big.LITTLE SoCs to avoid thermal/efficiency stalls.
        (cores / 2).clamp(2, 6) as i32
    } else {
        (cores / 2).clamp(2, 8) as i32
    }
}

struct ResultAutoFreer<'a> {
    result: Option<ForgeSdResult>,
    free_fn: &'a libloading::Symbol<'a, FreeResultFn>,
}

impl Drop for ResultAutoFreer<'_> {
    fn drop(&mut self) {
        if let Some(res) = self.result.take() {
            // SAFETY: `res` was returned by `forge_sd_generate` from the exact same dynamic library.
            unsafe {
                (self.free_fn)(res);
            }
        }
    }
}

fn run_blocking_local_sd(
    models_dir: &Path,
    model_path: &Path,
    taesd_path: Option<&Path>,
    prompt: &str,
    negative_prompt: &str,
    width: u32,
    height: u32,
    steps: u32,
    cfg_scale: f32,
    seed: i64,
    vae_tiling: bool,
    evict_llm: bool,
    cancel: &CancellationToken,
) -> Result<Vec<u8>, AppError> {
    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }

    if !model_path.exists() {
        return Err(AppError::ImageArt(format!(
            "Local diffusion checkpoint not found at '{}'. Download & activate SD-Turbo in Settings → Audio & Art.",
            model_path.display()
        )));
    }
    if let Some(taesd) = taesd_path {
        if !taesd.exists() {
            return Err(AppError::ImageArt(format!(
                "Configured TAESD decoder not found at '{}'",
                taesd.display()
            )));
        }
    }

    let _serial = local_sd_lock()
        .lock()
        .map_err(|_| AppError::LockPoisoned("local_sd".into()))?;

    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }

    // Free any memory-mapped LLM weights before allocating Stable Diffusion tensors so
    // peak Android RAM is max(LLM, SD) rather than LLM + SD.
    if evict_llm {
        #[cfg(feature = "local-llama")]
        rpg_llm::clear_cached_local_model();
    }

    let loaded = try_load_sd_library(models_dir).map_err(|err| {
        AppError::ImageArt(format!(
            "On-device Stable Diffusion runtime '{}' is unavailable ({err}). Build it with scripts/build-sd-bridge.ps1.",
            FORGE_SD_LIB_FILENAME
        ))
    })?;

    let c_model = CString::new(model_path.to_string_lossy().as_ref())
        .map_err(|_| AppError::ImageArt("model_path contains interior NUL byte".into()))?;
    let c_taesd = match taesd_path {
        Some(p) => Some(
            CString::new(p.to_string_lossy().as_ref())
                .map_err(|_| AppError::ImageArt("taesd_path contains interior NUL byte".into()))?,
        ),
        None => None,
    };
    let c_prompt = CString::new(prompt.replace('\0', " "))
        .map_err(|_| AppError::ImageArt("prompt contains interior NUL byte".into()))?;
    let c_neg = CString::new(negative_prompt.replace('\0', " "))
        .map_err(|_| AppError::ImageArt("negative_prompt contains interior NUL byte".into()))?;

    let req = ForgeSdGenerateRequest {
        model_path: c_model.as_ptr(),
        taesd_path: c_taesd
            .as_ref()
            .map_or(std::ptr::null(), |s| s.as_ptr()),
        prompt: c_prompt.as_ptr(),
        negative_prompt: c_neg.as_ptr(),
        width: round_to_multiple_of_64(width),
        height: round_to_multiple_of_64(height),
        steps: steps.clamp(1, 60) as i32,
        cfg_scale: cfg_scale.clamp(0.0, 20.0),
        seed,
        n_threads: resolve_sd_threads(),
        vae_tiling: if vae_tiling { 1 } else { 0 },
        sample_method: 0, // euler_a (best default for SD-Turbo & SD 1.5/2.1)
    };

    // SAFETY: ABI version was verified during `try_load_sd_library`, all pointers stay alive
    // across `forge_sd_generate`, and `ResultAutoFreer` unconditionally releases native buffers.
    let (w, h, channels, raw_pixels) = unsafe {
        let generate_fn: libloading::Symbol<'_, GenerateFn> = loaded
            .lib
            .get(b"forge_sd_generate\0")
            .map_err(|e| AppError::ImageArt(format!("missing forge_sd_generate symbol: {e}")))?;
        let free_fn: libloading::Symbol<'_, FreeResultFn> = loaded
            .lib
            .get(b"forge_sd_free_result\0")
            .map_err(|e| AppError::ImageArt(format!("missing forge_sd_free_result symbol: {e}")))?;

        let raw_result = generate_fn(&req);
        let guard = ResultAutoFreer {
            result: Some(raw_result),
            free_fn: &free_fn,
        };
        let res = guard.result.as_ref().expect("just inserted");

        if !res.error_message.is_null() {
            let msg = CStr::from_ptr(res.error_message)
                .to_string_lossy()
                .into_owned();
            return Err(AppError::ImageArt(format!(
                "local stable-diffusion.cpp failed: {msg}"
            )));
        }
        if res.data.is_null() || res.width == 0 || res.height == 0 || res.channels == 0 {
            return Err(AppError::ImageArt(
                "local stable-diffusion.cpp returned empty image buffer".into(),
            ));
        }

        let byte_len = (res.width as usize)
            .checked_mul(res.height as usize)
            .and_then(|n| n.checked_mul(res.channels as usize))
            .ok_or_else(|| AppError::ImageArt("image buffer size overflow".into()))?;
        let slice = std::slice::from_raw_parts(res.data, byte_len);
        (res.width, res.height, res.channels, slice.to_vec())
    };

    // Dropping `loaded` unloads the isolated `.so` / `.dll` if OS reference count drops to 0.
    drop(loaded);

    if cancel.is_cancelled() {
        return Err(AppError::Cancelled);
    }

    encode_rgb_to_png(w, h, channels, &raw_pixels)
}

/// Runs isolated, load-generate-unload on-device Stable Diffusion inference asynchronously on a
/// blocking worker thread and returns `(png_bytes, "image/png")`.
pub async fn generate_local_scene_art_png(
    cfg: &ImageArtSettings,
    models_dir: &Path,
    prompt: &str,
    seed: i64,
    cancel: CancellationToken,
) -> Result<(Vec<u8>, String), AppError> {
    let model_path = cfg
        .local_model_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| {
            AppError::ImageArt(
                "No on-device diffusion checkpoint selected. Download & activate SD-Turbo in Settings → Audio & Art."
                    .into(),
            )
        })?;

    let taesd_path = cfg
        .local_taesd_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    let models_dir_owned = models_dir.to_path_buf();
    let prompt_owned = prompt.to_string();
    let negative_owned = cfg.negative_prompt.clone();
    let width = cfg.width;
    let height = cfg.height;
    let steps = cfg.steps;
    let cfg_scale = cfg.cfg_scale;
    let vae_tiling = cfg.vae_tiling;
    let evict_llm = cfg.evict_llm_before_generation;

    let png_bytes = tokio::task::spawn_blocking(move || {
        run_blocking_local_sd(
            &models_dir_owned,
            &model_path,
            taesd_path.as_deref(),
            &prompt_owned,
            &negative_owned,
            width,
            height,
            steps,
            cfg_scale,
            seed,
            vae_tiling,
            evict_llm,
            &cancel,
        )
    })
    .await
    .map_err(|e| AppError::ImageArt(format!("local SD worker task failed: {e}")))??;

    Ok((png_bytes, "image/png".to_string()))
}

/// Runs isolated `stable-diffusion.cpp` inference with explicit parameters and writes the PNG
/// atomically to `output_path`. Used by `ComputeArbiter` (`evict_llm = false` since the arbiter
/// already owns HTP0/RAM eviction & restoration).
#[allow(clippy::too_many_arguments)]
pub async fn generate_local_art_to_file(
    cfg: &ImageArtSettings,
    models_dir: &Path,
    prompt: &str,
    negative_prompt: &str,
    width: u32,
    height: u32,
    steps: u32,
    seed: i64,
    vae_tiling: bool,
    evict_llm: bool,
    output_path: &Path,
    cancel: CancellationToken,
) -> Result<PathBuf, AppError> {
    let model_path = cfg
        .local_model_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from)
        .ok_or_else(|| {
            AppError::ImageArt(
                "No on-device diffusion checkpoint selected. Download & activate SD-Turbo in Settings → Audio & Art."
                    .into(),
            )
        })?;

    let taesd_path = cfg
        .local_taesd_path
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(PathBuf::from);

    let models_dir_owned = models_dir.to_path_buf();
    let prompt_owned = prompt.to_string();
    let negative_owned = negative_prompt.to_string();
    let cfg_scale = cfg.cfg_scale;
    let out_owned = output_path.to_path_buf();

    tokio::task::spawn_blocking(move || {
        let png_bytes = run_blocking_local_sd(
            &models_dir_owned,
            &model_path,
            taesd_path.as_deref(),
            &prompt_owned,
            &negative_owned,
            width,
            height,
            steps,
            cfg_scale,
            seed,
            vae_tiling,
            evict_llm,
            &cancel,
        )?;
        if cancel.is_cancelled() {
            return Err(AppError::Cancelled);
        }
        if let Some(parent) = out_owned.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let tmp_path = out_owned.with_extension("png.tmp");
        std::fs::write(&tmp_path, &png_bytes)?;
        std::fs::rename(&tmp_path, &out_owned)?;
        Ok(out_owned)
    })
    .await
    .map_err(|e| AppError::ImageArt(format!("local SD worker task failed: {e}")))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_library_paths_prioritizes_explicit_and_android_native_dirs() {
        let models_dir = Path::new("/data/user/0/com.forgeandfable.app/files/models");
        let paths = candidate_library_paths_with_env(
            models_dir,
            Some("/custom/libforge_sd.so"),
            Some("/data/app/com.forgeandfable.app/lib/arm64"),
            Some("/data/app/com.forgeandfable.app/lib/arm64;/vendor/lib/rfsa/adsp"),
        );

        assert_eq!(paths[0], PathBuf::from("/custom/libforge_sd.so"));
        assert_eq!(
            paths[1],
            PathBuf::from("/data/app/com.forgeandfable.app/lib/arm64").join(FORGE_SD_LIB_FILENAME)
        );
        // Duplicate first segment from ADSP_LIBRARY_PATH is deduplicated cleanly.
        assert!(paths.contains(&models_dir.join(FORGE_SD_LIB_FILENAME)));
        assert_eq!(paths.last(), Some(&PathBuf::from(FORGE_SD_LIB_FILENAME)));
    }

    #[test]
    fn candidate_library_paths_falls_back_to_adsp_library_path_first_segment() {
        let models_dir = Path::new("/tmp/models");
        let paths = candidate_library_paths_with_env(
            models_dir,
            None,
            None,
            Some("/data/app/~~abc/lib/arm64;/vendor/lib/rfsa/adsp"),
        );

        assert_eq!(
            paths[0],
            PathBuf::from("/data/app/~~abc/lib/arm64").join(FORGE_SD_LIB_FILENAME)
        );
    }
}

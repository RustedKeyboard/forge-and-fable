use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use reqwest::header::{CONTENT_LENGTH, CONTENT_RANGE, ETAG, RANGE};
use reqwest::{Client, StatusCode};
use rpg_llm::CancellationToken;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::AppError;
use crate::hardware_profiler::{
    model_final_path, model_meta_path, model_part_path, normalize_download_url,
    read_model_metadata, write_model_metadata, MobileModelSpec, ModelDownloadMetadata,
};
use crate::mobile_bridge::{MobileBridgeHandle, MobileDownloadGuardState};
use crate::state::now_epoch_s;

const HF_API_BASE_URL: &str = "https://huggingface.co";
const PROGRESS_EMIT_INTERVAL: Duration = Duration::from_millis(120);
const HASH_BUFFER_BYTES: usize = 256 * 1024;

/// Streaming progress & lifecycle events sent over `tauri::ipc::Channel` during model downloads.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "event", content = "data", rename_all = "camelCase")]
pub enum ModelDownloadEvent {
    Started {
        model_id: String,
        filename: String,
        resumed_from_bytes: u64,
        total_bytes: Option<u64>,
        expected_sha256: Option<String>,
    },
    Progress {
        model_id: String,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
        speed_bytes_per_sec: u64,
        fraction: Option<f64>,
    },
    Verifying {
        model_id: String,
    },
    Completed(DownloadedModelInfo),
    Paused {
        model_id: String,
        downloaded_bytes: u64,
        total_bytes: Option<u64>,
    },
    Error {
        model_id: String,
        code: String,
        message: String,
    },
}

/// Result returned when a model download completes and passes SHA-256 verification.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DownloadedModelInfo {
    pub model_id: String,
    pub filename: String,
    pub file_path: String,
    pub file_size_bytes: u64,
    pub sha256: String,
    pub verified: bool,
    pub resumed_from_bytes: u64,
}

/// Optional overrides (primarily for deterministic integration tests against local mock servers).
#[derive(Debug, Clone)]
pub struct DownloadOptions {
    pub hf_api_base_url: String,
    pub skip_disk_space_check: bool,
    pub connect_timeout_secs: u64,
}

impl Default for DownloadOptions {
    fn default() -> Self {
        Self {
            hf_api_base_url: HF_API_BASE_URL.to_string(),
            skip_disk_space_check: false,
            connect_timeout_secs: 30,
        }
    }
}

/// RAII guard that releases the native Android/iOS keep-awake download guard when dropped.
struct MobileGuardDropper {
    bridge: MobileBridgeHandle,
    model_id: String,
}

impl Drop for MobileGuardDropper {
    fn drop(&mut self) {
        self.bridge.set_download_guard(&MobileDownloadGuardState {
            model_id: self.model_id.clone(),
            active: false,
            downloaded_bytes: 0,
            total_bytes: None,
        });
    }
}

/// Computes lowercase hex SHA-256 digest of a file on disk using streaming 256 KB reads
/// (safe for 5+ GB GGUF models on mobile devices without loading the file into RAM).
pub fn compute_file_sha256(path: &Path) -> Result<String, AppError> {
    let mut file = File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; HASH_BUFFER_BYTES];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let digest = hasher.finalize();
    Ok(hex_lower(&digest))
}

fn hex_lower(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for b in bytes {
        use std::fmt::Write as _;
        let _ = write!(&mut out, "{b:02x}");
    }
    out
}

fn is_valid_sha256_hex(s: &str) -> bool {
    let trimmed = s.trim();
    trimmed.len() == 64 && trimmed.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Parses an HTTP `Content-Range` header (e.g. `bytes 1024-2047/4096`) into `(start, total)`.
pub fn parse_content_range(header: &str) -> Option<(u64, Option<u64>)> {
    let trimmed = header.trim();
    let rest = trimmed.strip_prefix("bytes ")?;
    let (range_part, total_part) = rest.split_once('/')?;
    let total = if total_part.trim() == "*" {
        None
    } else {
        total_part.trim().parse::<u64>().ok()
    };
    if range_part.trim() == "*" {
        return Some((0, total));
    }
    let (start_str, _end_str) = range_part.split_once('-')?;
    let start = start_str.trim().parse::<u64>().ok()?;
    Some((start, total))
}

/// Resolves the authoritative expected SHA-256 hash for `spec`:
/// 1. Pinned `spec.sha256` from `mobile_models.json` if present.
/// 2. Cached `expected_sha256` in `.meta.json` from a previous paused transfer.
/// 3. Hugging Face Hub tree API (`/api/models/{repo}/tree/main`) when `spec.verify_from_hf_api` is true.
pub async fn resolve_expected_sha256(
    client: &Client,
    spec: &MobileModelSpec,
    existing_meta: Option<&ModelDownloadMetadata>,
    hf_api_base_url: &str,
) -> Option<String> {
    if let Some(ref pinned) = spec.sha256 {
        if is_valid_sha256_hex(pinned) {
            return Some(pinned.trim().to_ascii_lowercase());
        }
    }

    if let Some(cached) = existing_meta.and_then(|m| m.expected_sha256.as_deref()) {
        if is_valid_sha256_hex(cached) {
            return Some(cached.trim().to_ascii_lowercase());
        }
    }

    if !spec.verify_from_hf_api || spec.repo.trim().is_empty() {
        return None;
    }

    let base = hf_api_base_url.trim_end_matches('/');
    let url = format!("{base}/api/models/{}/tree/main", spec.repo.trim());
    let resp = client
        .get(&url)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let entries: Vec<serde_json::Value> = resp.json().await.ok()?;
    for entry in entries {
        let path_match = entry
            .get("path")
            .and_then(|v| v.as_str())
            .map(|p| p == spec.filename || p.ends_with(&format!("/{}", spec.filename)))
            .unwrap_or(false);
        if !path_match {
            continue;
        }
        // Standard Hugging Face LFS OID (SHA-256)
        if let Some(oid) = entry
            .get("lfs")
            .and_then(|l| l.get("oid"))
            .and_then(|v| v.as_str())
        {
            if is_valid_sha256_hex(oid) {
                return Some(oid.to_ascii_lowercase());
            }
        }
        if let Some(sha) = entry.get("sha256").and_then(|v| v.as_str()) {
            if is_valid_sha256_hex(sha) {
                return Some(sha.to_ascii_lowercase());
            }
        }
    }
    None
}

/// Resumable HTTP `Range` downloader with streaming `sha2::Sha256` verification and atomic rename.
///
/// - Preserves `<models_dir>/<filename>.part` on pause/cancel so the next call resumes seamlessly.
/// - Engages `MobileBridgeHandle::set_download_guard` while active on Android/iOS.
/// - Verifies SHA-256 against pinned hash or Hugging Face API / `X-Linked-Etag` hash before atomic rename.
pub async fn download_model_resumable(
    spec: &MobileModelSpec,
    models_dir: &Path,
    free_disk_mb: u64,
    mobile_bridge: &MobileBridgeHandle,
    cancel: CancellationToken,
    options: DownloadOptions,
    emit: Arc<dyn Fn(ModelDownloadEvent) + Send + Sync>,
) -> Result<DownloadedModelInfo, AppError> {
    std::fs::create_dir_all(models_dir)?;

    let final_path = model_final_path(models_dir, &spec.filename)?;
    let part_path = model_part_path(models_dir, &spec.filename)?;
    let mut meta = read_model_metadata(models_dir, &spec.filename).unwrap_or_else(|| {
        ModelDownloadMetadata {
            model_id: spec.id.clone(),
            filename: spec.filename.clone(),
            ..Default::default()
        }
    });

    // If the verified final file already exists on disk, return immediately!
    if final_path.exists() {
        let size = std::fs::metadata(&final_path)?.len();
        if size > 0 {
            let actual_sha = if let Some(cached) = meta.actual_sha256.clone().filter(|_| meta.verified)
            {
                cached
            } else {
                emit(ModelDownloadEvent::Verifying {
                    model_id: spec.id.clone(),
                });
                compute_file_sha256(&final_path)?
            };
            let verified = match spec.sha256.as_deref().or(meta.expected_sha256.as_deref()) {
                Some(exp) if is_valid_sha256_hex(exp) => exp.eq_ignore_ascii_case(&actual_sha),
                _ => meta.verified,
            };
            let info = DownloadedModelInfo {
                model_id: spec.id.clone(),
                filename: spec.filename.clone(),
                file_path: final_path.to_string_lossy().to_string(),
                file_size_bytes: size,
                sha256: actual_sha,
                verified,
                resumed_from_bytes: size,
            };
            emit(ModelDownloadEvent::Completed(info.clone()));
            return Ok(info);
        }
    }

    let existing_bytes = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
    if !options.skip_disk_space_check {
        let already_mb = existing_bytes / (1024 * 1024);
        if free_disk_mb.saturating_add(already_mb) < spec.min_free_disk_mb {
            let err = AppError::InsufficientStorage(format!(
                "model '{}' requires at least {} MB free disk space (only {} MB available)",
                spec.name, spec.min_free_disk_mb, free_disk_mb
            ));
            emit(ModelDownloadEvent::Error {
                model_id: spec.id.clone(),
                code: err.code().to_string(),
                message: err.to_string(),
            });
            return Err(err);
        }
    }

    let download_url = normalize_download_url(&spec.download_url);
    if !download_url.starts_with("http://") && !download_url.starts_with("https://") {
        let err = AppError::DownloadFailed(format!(
            "invalid download_url for model '{}': '{}'",
            spec.id, download_url
        ));
        emit(ModelDownloadEvent::Error {
            model_id: spec.id.clone(),
            code: err.code().to_string(),
            message: err.to_string(),
        });
        return Err(err);
    }

    let mut client_builder = Client::builder()
        .connect_timeout(Duration::from_secs(options.connect_timeout_secs))
        .user_agent("ForgeAndFable/0.1 (Tauri v2 Resumable Model Downloader)");
    let is_loopback = |u: &str| {
        u.starts_with("http://127.0.0.1")
            || u.starts_with("http://localhost")
            || u.starts_with("http://[::1]")
    };
    if is_loopback(&download_url) || is_loopback(&options.hf_api_base_url) {
        client_builder = client_builder.no_proxy();
    }
    let client = client_builder.build()?;

    let mut expected_sha256 =
        resolve_expected_sha256(&client, spec, Some(&meta), &options.hf_api_base_url).await;
    if expected_sha256.is_some() {
        meta.expected_sha256 = expected_sha256.clone();
        let _ = write_model_metadata(models_dir, &spec.filename, &meta);
    }

    mobile_bridge.set_download_guard(&MobileDownloadGuardState {
        model_id: spec.id.clone(),
        active: true,
        downloaded_bytes: existing_bytes,
        total_bytes: meta.total_bytes,
    });
    let _guard_dropper = MobileGuardDropper {
        bridge: mobile_bridge.clone(),
        model_id: spec.id.clone(),
    };

    if cancel.is_cancelled() {
        emit(ModelDownloadEvent::Paused {
            model_id: spec.id.clone(),
            downloaded_bytes: existing_bytes,
            total_bytes: meta.total_bytes,
        });
        return Err(AppError::Cancelled);
    }

    // Issue GET with Range header when resuming an existing .part file.
    let mut req = client.get(&download_url);
    if existing_bytes > 0 {
        req = req.header(RANGE, format!("bytes={existing_bytes}-"));
    }

    let response = tokio::select! {
        biased;
        _ = cancel.cancelled() => {
            emit(ModelDownloadEvent::Paused {
                model_id: spec.id.clone(),
                downloaded_bytes: existing_bytes,
                total_bytes: meta.total_bytes,
            });
            return Err(AppError::Cancelled);
        }
        res = req.send() => res?,
    };

    // Inspect optional X-Linked-Etag / ETag SHA-256 hint if no hash was known yet.
    if expected_sha256.is_none() {
        for hdr_name in ["x-linked-etag", "etag"] {
            if let Some(val) = response.headers().get(hdr_name).and_then(|h| h.to_str().ok()) {
                let unquoted = val.trim().trim_matches('"');
                if is_valid_sha256_hex(unquoted) {
                    expected_sha256 = Some(unquoted.to_ascii_lowercase());
                    meta.expected_sha256 = expected_sha256.clone();
                    break;
                }
            }
        }
    }
    if let Some(etag) = response.headers().get(ETAG).and_then(|h| h.to_str().ok()) {
        meta.etag = Some(etag.to_string());
    }

    let status = response.status();
    let (resumed_from_bytes, total_bytes, skip_network_body) = match status {
        StatusCode::PARTIAL_CONTENT => {
            let content_range = response
                .headers()
                .get(CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_content_range);
            let content_len = response
                .headers()
                .get(CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok());

            match content_range {
                Some((start, total)) if start == existing_bytes => {
                    let resolved_total = total.or_else(|| content_len.map(|c| existing_bytes + c));
                    (existing_bytes, resolved_total, false)
                }
                _ => {
                    // Server returned unexpected range start; restart cleanly from 0.
                    let err = AppError::DownloadFailed(
                        "server returned mismatched Content-Range offset; please retry".into(),
                    );
                    emit(ModelDownloadEvent::Error {
                        model_id: spec.id.clone(),
                        code: err.code().to_string(),
                        message: err.to_string(),
                    });
                    return Err(err);
                }
            }
        }
        StatusCode::OK => {
            let content_len = response
                .headers()
                .get(CONTENT_LENGTH)
                .and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse::<u64>().ok());
            // Server ignored Range or this is a fresh download: start from byte 0.
            (0, content_len, false)
        }
        StatusCode::RANGE_NOT_SATISFIABLE => {
            // Check if .part already holds the complete file!
            let total = response
                .headers()
                .get(CONTENT_RANGE)
                .and_then(|v| v.to_str().ok())
                .and_then(parse_content_range)
                .and_then(|(_, total)| total)
                .or(meta.total_bytes);
            if total.is_some_and(|t| t == existing_bytes && existing_bytes > 0) {
                (existing_bytes, total, true)
            } else {
                // Corrupt oversized .part — remove and fail clearly so next retry starts fresh.
                let _ = std::fs::remove_file(&part_path);
                let err = AppError::DownloadFailed(
                    "HTTP 416 Range Not Satisfiable (cleared stale .part file; retry download)"
                        .into(),
                );
                emit(ModelDownloadEvent::Error {
                    model_id: spec.id.clone(),
                    code: err.code().to_string(),
                    message: err.to_string(),
                });
                return Err(err);
            }
        }
        other => {
            let err = AppError::DownloadFailed(format!(
                "download server returned HTTP {} for '{}'",
                other.as_u16(),
                spec.filename
            ));
            emit(ModelDownloadEvent::Error {
                model_id: spec.id.clone(),
                code: err.code().to_string(),
                message: err.to_string(),
            });
            return Err(err);
        }
    };

    meta.total_bytes = total_bytes.or(meta.total_bytes);
    write_model_metadata(models_dir, &spec.filename, &meta)?;

    emit(ModelDownloadEvent::Started {
        model_id: spec.id.clone(),
        filename: spec.filename.clone(),
        resumed_from_bytes,
        total_bytes,
        expected_sha256: expected_sha256.clone(),
    });

    let mut downloaded_bytes = resumed_from_bytes;

    if !skip_network_body {
        let mut file = if resumed_from_bytes > 0 {
            let mut f = OpenOptions::new().create(true).append(true).open(&part_path)?;
            f.seek(SeekFrom::End(0))?;
            f
        } else {
            OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .open(&part_path)?
        };

        let mut stream = response.bytes_stream();
        let started_at = Instant::now();
        let mut session_bytes: u64 = 0;
        let mut last_emit = Instant::now() - PROGRESS_EMIT_INTERVAL;

        loop {
            let next_chunk = tokio::select! {
                biased;
                _ = cancel.cancelled() => {
                    let _ = file.flush();
                    emit(ModelDownloadEvent::Paused {
                        model_id: spec.id.clone(),
                        downloaded_bytes,
                        total_bytes,
                    });
                    return Err(AppError::Cancelled);
                }
                item = stream.next() => item,
            };

            let Some(chunk_res) = next_chunk else {
                break;
            };
            let chunk = chunk_res.map_err(|e| {
                let err = AppError::Http(e);
                emit(ModelDownloadEvent::Error {
                    model_id: spec.id.clone(),
                    code: err.code().to_string(),
                    message: err.to_string(),
                });
                err
            })?;

            file.write_all(&chunk)?;
            let n = chunk.len() as u64;
            downloaded_bytes = downloaded_bytes.saturating_add(n);
            session_bytes = session_bytes.saturating_add(n);

            if last_emit.elapsed() >= PROGRESS_EMIT_INTERVAL {
                let elapsed = started_at.elapsed().as_secs_f64().max(0.001);
                let speed = (session_bytes as f64 / elapsed) as u64;
                let fraction = total_bytes.map(|t| {
                    if t == 0 {
                        1.0
                    } else {
                        (downloaded_bytes as f64 / t as f64).clamp(0.0, 1.0)
                    }
                });
                emit(ModelDownloadEvent::Progress {
                    model_id: spec.id.clone(),
                    downloaded_bytes,
                    total_bytes,
                    speed_bytes_per_sec: speed,
                    fraction,
                });
                last_emit = Instant::now();
            }
        }

        file.flush()?;
        file.sync_all()?;

        // Emit final 100% progress pulse before SHA-256 verification.
        let elapsed = started_at.elapsed().as_secs_f64().max(0.001);
        let speed = (session_bytes as f64 / elapsed) as u64;
        emit(ModelDownloadEvent::Progress {
            model_id: spec.id.clone(),
            downloaded_bytes,
            total_bytes: total_bytes.or(Some(downloaded_bytes)),
            speed_bytes_per_sec: speed,
            fraction: Some(1.0),
        });
    }

    // Streaming SHA-256 verification on a blocking thread so the async runtime stays responsive.
    emit(ModelDownloadEvent::Verifying {
        model_id: spec.id.clone(),
    });
    let part_clone = part_path.clone();
    let actual_sha256 = tokio::task::spawn_blocking(move || compute_file_sha256(&part_clone))
        .await
        .map_err(|e| AppError::DownloadFailed(format!("SHA-256 worker panicked: {e}")))??;

    let verified = if let Some(ref expected) = expected_sha256 {
        if !expected.eq_ignore_ascii_case(&actual_sha256) {
            // Remove corrupt partial file so the next attempt starts clean.
            let _ = std::fs::remove_file(&part_path);
            let err = AppError::ChecksumMismatch {
                expected: expected.clone(),
                actual: actual_sha256,
            };
            emit(ModelDownloadEvent::Error {
                model_id: spec.id.clone(),
                code: err.code().to_string(),
                message: err.to_string(),
            });
            return Err(err);
        }
        true
    } else {
        false
    };

    // Atomic promotion `.part` -> final model file.
    if final_path.exists() {
        let _ = std::fs::remove_file(&final_path);
    }
    std::fs::rename(&part_path, &final_path)?;

    let final_size = std::fs::metadata(&final_path)?.len();
    meta.actual_sha256 = Some(actual_sha256.clone());
    meta.total_bytes = Some(final_size);
    meta.verified = verified;
    meta.completed_at = Some(now_epoch_s());
    write_model_metadata(models_dir, &spec.filename, &meta)?;

    let info = DownloadedModelInfo {
        model_id: spec.id.clone(),
        filename: spec.filename.clone(),
        file_path: final_path.to_string_lossy().to_string(),
        file_size_bytes: final_size,
        sha256: actual_sha256,
        verified,
        resumed_from_bytes,
    };
    emit(ModelDownloadEvent::Completed(info.clone()));
    Ok(info)
}

/// Deletes any installed model file, resumable `.part` file, and `.meta.json` sidecar.
pub fn delete_model_files(models_dir: &Path, filename: &str) -> Result<bool, AppError> {
    let mut removed_any = false;
    for path in [
        model_final_path(models_dir, filename)?,
        model_part_path(models_dir, filename)?,
        model_meta_path(models_dir, filename)?,
    ] {
        if path.exists() {
            std::fs::remove_file(path)?;
            removed_any = true;
        }
    }
    Ok(removed_any)
}

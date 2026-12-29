use std::path::Path;
use std::time::Duration;

use base64::Engine as _;
use reqwest::Client;
use rpg_core::SceneDescriptor;
use rpg_llm::CancellationToken;
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::error::AppError;
use crate::secret_store::{image_api_key_slot, SecretStore};
use crate::settings::{ImageArtSettings, ImageProviderKind};

const MAX_CACHED_IMAGES: usize = 200;
const COMFY_POLL_INTERVAL_MS: u64 = 500;

/// Cached PNG entry persisted in SQLite (`scene_art_cache` table).
#[derive(Debug, Clone)]
pub struct CachedSceneArt {
    pub prompt_hash: String,
    pub prompt: String,
    pub negative_prompt: String,
    pub provider_kind: String,
    pub model: String,
    pub width: u32,
    pub height: u32,
    pub mime_type: String,
    pub png_bytes: Vec<u8>,
    pub created_at: i64,
    pub last_accessed_at: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneArtCacheStats {
    pub entry_count: u64,
    pub total_bytes: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SceneArtResponse {
    pub prompt_hash: String,
    pub prompt: String,
    pub data_url: String,
    pub from_cache: bool,
    pub provider_kind: ImageProviderKind,
    pub width: u32,
    pub height: u32,
    pub byte_len: usize,
}

impl SceneArtResponse {
    pub fn from_cached(cached: &CachedSceneArt, from_cache: bool) -> Self {
        let encoded = base64::engine::general_purpose::STANDARD.encode(&cached.png_bytes);
        let data_url = format!("data:{};base64,{encoded}", cached.mime_type);
        let provider_kind = match cached.provider_kind.as_str() {
            "comfy_ui" => ImageProviderKind::ComfyUi,
            "automatic1111_forge" => ImageProviderKind::Automatic1111Forge,
            "open_ai_compatible" => ImageProviderKind::OpenAiCompatible,
            "local_on_device" => ImageProviderKind::LocalOnDevice,
            _ => ImageProviderKind::Disabled,
        };
        Self {
            prompt_hash: cached.prompt_hash.clone(),
            prompt: cached.prompt.clone(),
            data_url,
            from_cache,
            provider_kind,
            width: cached.width,
            height: cached.height,
            byte_len: cached.png_bytes.len(),
        }
    }
}

/// SQLite prompt-hash PNG cache stored alongside campaign data in `forge_and_fable.sqlite`.
pub struct SceneArtCache {
    conn: Connection,
}

impl SceneArtCache {
    pub fn open(path: impl AsRef<Path>) -> Result<Self, AppError> {
        let path_ref = path.as_ref();
        if let Some(parent) = path_ref.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(path_ref)
            .map_err(|e| AppError::Database(format!("failed to open art cache db: {e}")))?;
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA journal_mode = WAL;
             PRAGMA busy_timeout = 5000;",
        )
        .map_err(|e| AppError::Database(format!("failed to configure art cache pragmas: {e}")))?;
        let mut cache = Self { conn };
        cache.init_schema()?;
        Ok(cache)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self, AppError> {
        let conn = Connection::open_in_memory()
            .map_err(|e| AppError::Database(format!("failed to open in-memory art cache: {e}")))?;
        let mut cache = Self { conn };
        cache.init_schema()?;
        Ok(cache)
    }

    fn init_schema(&mut self) -> Result<(), AppError> {
        self.conn
            .execute_batch(
                "CREATE TABLE IF NOT EXISTS scene_art_cache (
                    prompt_hash TEXT PRIMARY KEY,
                    prompt TEXT NOT NULL,
                    negative_prompt TEXT NOT NULL,
                    provider_kind TEXT NOT NULL,
                    model TEXT NOT NULL,
                    width INTEGER NOT NULL,
                    height INTEGER NOT NULL,
                    mime_type TEXT NOT NULL,
                    png_bytes BLOB NOT NULL,
                    created_at INTEGER NOT NULL,
                    last_accessed_at INTEGER NOT NULL
                );
                CREATE INDEX IF NOT EXISTS idx_scene_art_cache_accessed
                    ON scene_art_cache(last_accessed_at);",
            )
            .map_err(|e| AppError::Database(format!("failed to init scene_art_cache table: {e}")))?;
        Ok(())
    }

    pub fn get_by_hash(
        &mut self,
        prompt_hash: &str,
        now_epoch_s: i64,
    ) -> Result<Option<CachedSceneArt>, AppError> {
        let found: Option<CachedSceneArt> = self
            .conn
            .query_row(
                "SELECT prompt_hash, prompt, negative_prompt, provider_kind, model,
                        width, height, mime_type, png_bytes, created_at, last_accessed_at
                 FROM scene_art_cache
                 WHERE prompt_hash = ?1",
                params![prompt_hash],
                |row| {
                    Ok(CachedSceneArt {
                        prompt_hash: row.get(0)?,
                        prompt: row.get(1)?,
                        negative_prompt: row.get(2)?,
                        provider_kind: row.get(3)?,
                        model: row.get(4)?,
                        width: row.get::<_, i64>(5)? as u32,
                        height: row.get::<_, i64>(6)? as u32,
                        mime_type: row.get(7)?,
                        png_bytes: row.get(8)?,
                        created_at: row.get(9)?,
                        last_accessed_at: row.get(10)?,
                    })
                },
            )
            .optional()
            .map_err(|e| AppError::Database(format!("art cache lookup failed: {e}")))?;

        if let Some(mut item) = found {
            let _ = self.conn.execute(
                "UPDATE scene_art_cache SET last_accessed_at = ?1 WHERE prompt_hash = ?2",
                params![now_epoch_s, prompt_hash],
            );
            item.last_accessed_at = now_epoch_s;
            return Ok(Some(item));
        }
        Ok(None)
    }

    pub fn put(&mut self, entry: &CachedSceneArt) -> Result<(), AppError> {
        self.conn
            .execute(
                "INSERT INTO scene_art_cache
                 (prompt_hash, prompt, negative_prompt, provider_kind, model,
                  width, height, mime_type, png_bytes, created_at, last_accessed_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(prompt_hash) DO UPDATE SET
                    prompt = excluded.prompt,
                    negative_prompt = excluded.negative_prompt,
                    provider_kind = excluded.provider_kind,
                    model = excluded.model,
                    width = excluded.width,
                    height = excluded.height,
                    mime_type = excluded.mime_type,
                    png_bytes = excluded.png_bytes,
                    last_accessed_at = excluded.last_accessed_at",
                params![
                    entry.prompt_hash,
                    entry.prompt,
                    entry.negative_prompt,
                    entry.provider_kind,
                    entry.model,
                    entry.width as i64,
                    entry.height as i64,
                    entry.mime_type,
                    entry.png_bytes,
                    entry.created_at,
                    entry.last_accessed_at
                ],
            )
            .map_err(|e| AppError::Database(format!("art cache insert failed: {e}")))?;
        let _ = self.prune_lru(MAX_CACHED_IMAGES);
        Ok(())
    }

    pub fn stats(&self) -> Result<SceneArtCacheStats, AppError> {
        self.conn
            .query_row(
                "SELECT COUNT(*), COALESCE(SUM(LENGTH(png_bytes)), 0) FROM scene_art_cache",
                [],
                |row| {
                    Ok(SceneArtCacheStats {
                        entry_count: row.get::<_, i64>(0)? as u64,
                        total_bytes: row.get::<_, i64>(1)? as u64,
                    })
                },
            )
            .map_err(|e| AppError::Database(format!("art cache stats failed: {e}")))
    }

    pub fn clear(&mut self) -> Result<usize, AppError> {
        self.conn
            .execute("DELETE FROM scene_art_cache", [])
            .map_err(|e| AppError::Database(format!("art cache clear failed: {e}")))
    }

    pub fn prune_lru(&mut self, max_entries: usize) -> Result<usize, AppError> {
        self.conn
            .execute(
                "DELETE FROM scene_art_cache
                 WHERE prompt_hash IN (
                     SELECT prompt_hash FROM scene_art_cache
                     ORDER BY last_accessed_at DESC
                     LIMIT -1 OFFSET ?1
                 )",
                params![max_entries as i64],
            )
            .map_err(|e| AppError::Database(format!("art cache prune failed: {e}")))
    }
}

/// Normalizes whitespace and produces a canonical dark-fantasy scene prompt combining
/// the deterministic `SceneDescriptor` with an optional LLM `image_prompt`.
pub fn build_scene_art_prompt(scene: &SceneDescriptor, custom_prompt: Option<&str>) -> String {
    let custom = custom_prompt.map(str::trim).filter(|s| !s.is_empty());
    let biome = scene.biome.as_snake_case().replace('_', " ");
    let time = format!("{:?}", scene.time_of_day).to_ascii_lowercase();
    let weather = format!("{:?}", scene.weather).to_ascii_lowercase();
    let lighting = format!("{:?}", scene.lighting)
        .to_ascii_lowercase()
        .replace("torchlightflicker", "flickering torchlight")
        .replace("arcaneglow", "arcane glow")
        .replace("pitchdark", "pitch dark");
    let mood = format!("{:?}", scene.mood).to_ascii_lowercase();

    let raw = match custom {
        Some(extra) => format!(
            "Dark fantasy tabletop RPG wide landscape illustration, {extra}. Setting: {biome}, {time}, {weather} weather, {lighting} lighting, {mood} atmosphere, rich oil painting style, cinematic depth, no text."
        ),
        None => format!(
            "Dark fantasy tabletop RPG wide landscape illustration of a {biome} at {time}, {weather} weather, {lighting} lighting, {mood} mood, detailed painterly environment art, atmospheric perspective, no text."
        ),
    };
    normalize_whitespace(&raw)
}

fn normalize_whitespace(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Computes a stable lowercase SHA-256 hex digest over normalized prompt + generation parameters
/// so identical scenes/prompts hit SQLite cache immediately across sessions.
pub fn compute_prompt_hash(
    prompt: &str,
    negative_prompt: &str,
    provider_kind: ImageProviderKind,
    model: &str,
    width: u32,
    height: u32,
) -> String {
    let mut hasher = Sha256::new();
    hasher.update(normalize_whitespace(prompt).to_ascii_lowercase().as_bytes());
    hasher.update(b"\n---\n");
    hasher.update(
        normalize_whitespace(negative_prompt)
            .to_ascii_lowercase()
            .as_bytes(),
    );
    hasher.update(b"\n---\n");
    hasher.update(provider_kind.as_str().as_bytes());
    hasher.update(b"\n---\n");
    hasher.update(model.trim().as_bytes());
    hasher.update(b"\n---\n");
    hasher.update(format!("{width}x{height}").as_bytes());
    let digest = hasher.finalize();
    let mut hex = String::with_capacity(digest.len() * 2);
    for b in digest {
        use std::fmt::Write;
        let _ = write!(&mut hex, "{b:02x}");
    }
    hex
}

/// Generates PNG bytes asynchronously via the configured ComfyUI, Automatic1111/Forge,
/// BYOK OpenAI-compatible image endpoint, or isolated on-device `stable-diffusion.cpp`.
pub async fn fetch_scene_art_png(
    cfg: &ImageArtSettings,
    secrets: &dyn SecretStore,
    models_dir: &Path,
    prompt: &str,
    cancel: CancellationToken,
) -> Result<(Vec<u8>, String), AppError> {
    if !cfg.enabled || cfg.provider_kind == ImageProviderKind::Disabled {
        return Err(AppError::ImageArt(
            "AI scene art is disabled in Settings (running in 100% offline modular mode)".into(),
        ));
    }
    cfg.validate()?;

    if cfg.provider_kind == ImageProviderKind::LocalOnDevice {
        let seed = derive_seed_from_prompt(prompt) as i64;
        return crate::local_sd::generate_local_scene_art_png(
            cfg,
            models_dir,
            prompt,
            seed,
            cancel,
        )
        .await;
    }

    let mut client_builder = Client::builder().timeout(Duration::from_secs(cfg.timeout_secs));
    let trimmed_url = cfg.base_url.trim();
    if trimmed_url.starts_with("http://127.0.0.1")
        || trimmed_url.starts_with("http://localhost")
        || trimmed_url.starts_with("http://[::1]")
    {
        client_builder = client_builder.no_proxy();
    }
    let client = client_builder.build()?;

    match cfg.provider_kind {
        ImageProviderKind::Disabled => Err(AppError::ImageArt("AI scene art is disabled".into())),
        ImageProviderKind::LocalOnDevice => unreachable!("handled above"),
        ImageProviderKind::Automatic1111Forge => {
            fetch_a1111_forge(&client, cfg, prompt, cancel).await
        }
        ImageProviderKind::ComfyUi => fetch_comfyui(&client, cfg, prompt, cancel).await,
        ImageProviderKind::OpenAiCompatible => {
            let slot = image_api_key_slot(&cfg.profile_id)?;
            let api_key = secrets.get_secret(&slot)?;
            let is_local = cfg.base_url.starts_with("http://localhost")
                || cfg.base_url.starts_with("http://127.0.0.1");
            if api_key.as_deref().map(str::trim).unwrap_or("").is_empty() && !is_local {
                return Err(AppError::ImageArt(format!(
                    "Image API key is not configured in SecretStore for profile '{}'",
                    cfg.profile_id
                )));
            }
            fetch_openai_image(&client, cfg, api_key.as_deref(), prompt, cancel).await
        }
    }
}

async fn fetch_a1111_forge(
    client: &Client,
    cfg: &ImageArtSettings,
    prompt: &str,
    cancel: CancellationToken,
) -> Result<(Vec<u8>, String), AppError> {
    let url = format!("{}/sdapi/v1/txt2img", cfg.base_url.trim_end_matches('/'));
    let mut body = serde_json::json!({
        "prompt": prompt,
        "negative_prompt": cfg.negative_prompt,
        "width": cfg.width,
        "height": cfg.height,
        "steps": cfg.steps,
        "cfg_scale": cfg.cfg_scale,
        "batch_size": 1,
        "n_iter": 1,
    });
    if !cfg.model.trim().is_empty() {
        body["override_settings"] = serde_json::json!({
            "sd_model_checkpoint": cfg.model.trim()
        });
    }

    let resp = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(AppError::Cancelled),
        r = client.post(&url).json(&body).send() => r?,
    };

    if !resp.status().is_success() {
        let status = resp.status();
        let err_text = resp.text().await.unwrap_or_default();
        return Err(AppError::ImageArt(format!(
            "Forge/A1111 returned HTTP {status}: {}",
            truncate_err(&err_text)
        )));
    }

    let payload: serde_json::Value = resp.json().await?;
    let raw_b64 = payload
        .get("images")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .and_then(|v| v.as_str())
        .ok_or_else(|| AppError::ImageArt("Forge/A1111 response missing images[0]".into()))?;

    let bytes = decode_base64_image(raw_b64)?;
    let mime = detect_image_mime(&bytes).to_string();
    Ok((bytes, mime))
}

async fn fetch_comfyui(
    client: &Client,
    cfg: &ImageArtSettings,
    prompt: &str,
    cancel: CancellationToken,
) -> Result<(Vec<u8>, String), AppError> {
    let base = cfg.base_url.trim_end_matches('/');
    let ckpt = if cfg.model.trim().is_empty() {
        "v1-5-pruned-emaonly.safetensors"
    } else {
        cfg.model.trim()
    };

    // Standard ComfyUI txt2img API graph.
    let seed = derive_seed_from_prompt(prompt);
    let workflow = serde_json::json!({
        "prompt": {
            "3": {
                "class_type": "KSampler",
                "inputs": {
                    "seed": seed,
                    "steps": cfg.steps,
                    "cfg": cfg.cfg_scale,
                    "sampler_name": "euler",
                    "scheduler": "normal",
                    "denoise": 1.0,
                    "model": ["4", 0],
                    "positive": ["6", 0],
                    "negative": ["7", 0],
                    "latent_image": ["5", 0]
                }
            },
            "4": {
                "class_type": "CheckpointLoaderSimple",
                "inputs": { "ckpt_name": ckpt }
            },
            "5": {
                "class_type": "EmptyLatentImage",
                "inputs": { "width": cfg.width, "height": cfg.height, "batch_size": 1 }
            },
            "6": {
                "class_type": "CLIPTextEncode",
                "inputs": { "text": prompt, "clip": ["4", 1] }
            },
            "7": {
                "class_type": "CLIPTextEncode",
                "inputs": { "text": cfg.negative_prompt, "clip": ["4", 1] }
            },
            "8": {
                "class_type": "VAEDecode",
                "inputs": { "samples": ["3", 0], "vae": ["4", 2] }
            },
            "9": {
                "class_type": "SaveImage",
                "inputs": { "filename_prefix": "forge_fable", "images": ["8", 0] }
            }
        }
    });

    let queue_url = format!("{base}/prompt");
    let queue_resp = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(AppError::Cancelled),
        r = client.post(&queue_url).json(&workflow).send() => r?,
    };
    if !queue_resp.status().is_success() {
        let status = queue_resp.status();
        let err_text = queue_resp.text().await.unwrap_or_default();
        return Err(AppError::ImageArt(format!(
            "ComfyUI /prompt returned HTTP {status}: {}",
            truncate_err(&err_text)
        )));
    }
    let queue_json: serde_json::Value = queue_resp.json().await?;
    let prompt_id = queue_json
        .get("prompt_id")
        .and_then(|v| v.as_str())
        .ok_or_else(|| AppError::ImageArt("ComfyUI response missing prompt_id".into()))?
        .to_string();

    // Poll /history/{prompt_id} until output image metadata appears or timeout/cancel.
    let history_url = format!("{base}/history/{prompt_id}");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(cfg.timeout_secs);
    let (filename, subfolder, folder_type) = loop {
        if cancel.is_cancelled() {
            return Err(AppError::Cancelled);
        }
        if tokio::time::Instant::now() >= deadline {
            return Err(AppError::ImageArt(format!(
                "ComfyUI timed out waiting for prompt_id '{prompt_id}'"
            )));
        }

        let hist_resp = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(AppError::Cancelled),
            r = client.get(&history_url).send() => r?,
        };
        if hist_resp.status().is_success() {
            if let Ok(hist_json) = hist_resp.json::<serde_json::Value>().await {
                if let Some(entry) = hist_json.get(&prompt_id) {
                    if let Some(img_meta) = find_first_comfy_image(entry) {
                        break img_meta;
                    }
                }
            }
        }

        tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(AppError::Cancelled),
            _ = tokio::time::sleep(Duration::from_millis(COMFY_POLL_INTERVAL_MS)) => {}
        }
    };

    let view_url = format!("{base}/view");
    let view_resp = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(AppError::Cancelled),
        r = client
            .get(&view_url)
            .query(&[
                ("filename", filename.as_str()),
                ("subfolder", subfolder.as_str()),
                ("type", folder_type.as_str()),
            ])
            .send() => r?,
    };
    if !view_resp.status().is_success() {
        return Err(AppError::ImageArt(format!(
            "ComfyUI /view returned HTTP {}",
            view_resp.status()
        )));
    }
    let bytes = view_resp.bytes().await?.to_vec();
    if bytes.is_empty() {
        return Err(AppError::ImageArt("ComfyUI /view returned empty image".into()));
    }
    let mime = detect_image_mime(&bytes).to_string();
    Ok((bytes, mime))
}

fn find_first_comfy_image(entry: &serde_json::Value) -> Option<(String, String, String)> {
    let outputs = entry.get("outputs")?.as_object()?;
    for node_out in outputs.values() {
        if let Some(images) = node_out.get("images").and_then(|v| v.as_array()) {
            if let Some(first) = images.first() {
                let filename = first.get("filename")?.as_str()?.to_string();
                let subfolder = first
                    .get("subfolder")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let folder_type = first
                    .get("type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("output")
                    .to_string();
                return Some((filename, subfolder, folder_type));
            }
        }
    }
    None
}

async fn fetch_openai_image(
    client: &Client,
    cfg: &ImageArtSettings,
    api_key: Option<&str>,
    prompt: &str,
    cancel: CancellationToken,
) -> Result<(Vec<u8>, String), AppError> {
    let url = format!("{}/images/generations", cfg.base_url.trim_end_matches('/'));
    let model = if cfg.model.trim().is_empty() {
        "gpt-image-1"
    } else {
        cfg.model.trim()
    };
    let size = format!("{}x{}", cfg.width, cfg.height);
    let body = serde_json::json!({
        "model": model,
        "prompt": prompt,
        "n": 1,
        "size": size,
        "response_format": "b64_json",
    });

    let mut req = client.post(&url).json(&body);
    if let Some(key) = api_key.map(str::trim).filter(|k| !k.is_empty()) {
        req = req.bearer_auth(key);
    }

    let resp = tokio::select! {
        biased;
        _ = cancel.cancelled() => return Err(AppError::Cancelled),
        r = req.send() => r?,
    };
    if !resp.status().is_success() {
        let status = resp.status();
        let err_text = resp.text().await.unwrap_or_default();
        return Err(AppError::ImageArt(format!(
            "BYOK image API returned HTTP {status}: {}",
            truncate_err(&err_text)
        )));
    }

    let payload: serde_json::Value = resp.json().await?;
    let first = payload
        .get("data")
        .and_then(|v| v.as_array())
        .and_then(|arr| arr.first())
        .ok_or_else(|| AppError::ImageArt("BYOK image response missing data[0]".into()))?;

    if let Some(b64) = first.get("b64_json").and_then(|v| v.as_str()) {
        let bytes = decode_base64_image(b64)?;
        let mime = detect_image_mime(&bytes).to_string();
        return Ok((bytes, mime));
    }

    if let Some(img_url) = first.get("url").and_then(|v| v.as_str()) {
        let img_resp = tokio::select! {
            biased;
            _ = cancel.cancelled() => return Err(AppError::Cancelled),
            r = client.get(img_url).send() => r?,
        };
        if !img_resp.status().is_success() {
            return Err(AppError::ImageArt(format!(
                "Failed to fetch generated image URL (HTTP {})",
                img_resp.status()
            )));
        }
        let bytes = img_resp.bytes().await?.to_vec();
        let mime = detect_image_mime(&bytes).to_string();
        return Ok((bytes, mime));
    }

    Err(AppError::ImageArt(
        "BYOK image response contained neither b64_json nor url".into(),
    ))
}

fn decode_base64_image(raw: &str) -> Result<Vec<u8>, AppError> {
    let stripped = match raw.find("base64,") {
        Some(idx) => &raw[idx + 7..],
        None => raw,
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(stripped.trim())
        .map_err(|e| AppError::ImageArt(format!("invalid base64 image payload: {e}")))?;
    if bytes.is_empty() {
        return Err(AppError::ImageArt("decoded image payload is empty".into()));
    }
    Ok(bytes)
}

fn detect_image_mime(bytes: &[u8]) -> &'static str {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G']) {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        "image/png"
    }
}

fn derive_seed_from_prompt(prompt: &str) -> u64 {
    let digest = Sha256::digest(prompt.as_bytes());
    let mut arr = [0u8; 8];
    arr.copy_from_slice(&digest[..8]);
    u64::from_le_bytes(arr) & 0x7FFF_FFFF_FFFF_FFFF
}

fn truncate_err(s: &str) -> String {
    let trimmed = s.trim();
    if trimmed.len() <= 240 {
        trimmed.to_string()
    } else {
        format!("{}...", &trimmed[..240])
    }
}

import type {
  ImageArtSettings,
  ImageProviderKind,
  SceneArtRequest,
  SceneArtResponse,
  SceneDescriptor,
} from '../../types/ipc';
import type { PwaDatabase } from './db';

function normalizeWhitespace(s: string): string {
  return s.trim().split(/\s+/).join(' ');
}

export function buildSceneArtPrompt(
  scene: SceneDescriptor,
  customPrompt?: string | null,
): string {
  const custom = customPrompt?.trim();
  const biome = scene.biome.replace(/_/g, ' ');
  const lighting = scene.lighting
    .replace('torchlight_flicker', 'flickering torchlight')
    .replace('arcane_glow', 'arcane glow')
    .replace('pitch_dark', 'pitch dark');

  const raw = custom
    ? `Dark fantasy tabletop RPG wide landscape illustration, ${custom}. Setting: ${biome}, ${scene.time_of_day}, ${scene.weather} weather, ${lighting} lighting, ${scene.mood} atmosphere, rich oil painting style, cinematic depth, no text.`
    : `Dark fantasy tabletop RPG wide landscape illustration of a ${biome} at ${scene.time_of_day}, ${scene.weather} weather, ${lighting} lighting, ${scene.mood} mood, detailed painterly environment art, atmospheric perspective, no text.`;

  return normalizeWhitespace(raw);
}

export async function computePromptHash(
  prompt: string,
  negativePrompt: string,
  providerKind: ImageProviderKind,
  model: string,
  width: number,
  height: number,
): Promise<string> {
  const canonical = [
    normalizeWhitespace(prompt).toLowerCase(),
    normalizeWhitespace(negativePrompt).toLowerCase(),
    providerKind,
    model.trim(),
    `${width}x${height}`,
  ].join('\n---\n');

  if (typeof crypto !== 'undefined' && crypto.subtle?.digest) {
    const bytes = new TextEncoder().encode(canonical);
    const digest = await crypto.subtle.digest('SHA-256', bytes);
    return Array.from(new Uint8Array(digest))
      .map((b) => b.toString(16).padStart(2, '0'))
      .join('');
  }

  // Deterministic fallback hash when crypto.subtle is unavailable (e.g. plain HTTP dev IP)
  let h1 = 0xdeadbeef;
  let h2 = 0x41c6ce57;
  for (let i = 0; i < canonical.length; i++) {
    const ch = canonical.charCodeAt(i);
    h1 = Math.imul(h1 ^ ch, 2654435761);
    h2 = Math.imul(h2 ^ ch, 1597334677);
  }
  h1 = Math.imul(h1 ^ (h1 >>> 16), 2246822507) ^ Math.imul(h2 ^ (h2 >>> 13), 3266489909);
  h2 = Math.imul(h2 ^ (h2 >>> 16), 2246822507) ^ Math.imul(h1 ^ (h1 >>> 13), 3266489909);
  return `${(h1 >>> 0).toString(16).padStart(8, '0')}${(h2 >>> 0).toString(16).padStart(8, '0')}`;
}

export async function lookupCachedSceneArt(
  db: PwaDatabase,
  cfg: ImageArtSettings,
  request: SceneArtRequest,
): Promise<SceneArtResponse | null> {
  const prompt = buildSceneArtPrompt(request.scene, request.custom_prompt);
  const hash = await computePromptHash(
    prompt,
    cfg.negative_prompt,
    cfg.provider_kind,
    cfg.model,
    cfg.width,
    cfg.height,
  );
  return db.getSceneArt(hash, Math.floor(Date.now() / 1000));
}

export async function generateByokSceneArt(params: {
  db: PwaDatabase;
  cfg: ImageArtSettings;
  apiKey: string | null;
  request: SceneArtRequest;
  signal: AbortSignal;
}): Promise<SceneArtResponse> {
  const { db, cfg, apiKey, request, signal } = params;
  if (!cfg.enabled || cfg.provider_kind === 'disabled') {
    throw {
      code: 'image_art_error',
      message: 'AI scene art is disabled in Settings (offline modular visuals active).',
    };
  }
  if (cfg.provider_kind !== 'open_ai_compatible') {
    throw {
      code: 'not_supported_on_web',
      message:
        'Only OpenAI-Compatible BYOK image art is supported in the iOS PWA. Local SD-Turbo, ComfyUI, and A1111 require the Desktop/Android app.',
    };
  }

  const prompt = buildSceneArtPrompt(request.scene, request.custom_prompt);
  const hash = await computePromptHash(
    prompt,
    cfg.negative_prompt,
    cfg.provider_kind,
    cfg.model,
    cfg.width,
    cfg.height,
  );

  if (!request.force_regenerate) {
    const cached = await db.getSceneArt(hash, Math.floor(Date.now() / 1000));
    if (cached) return cached;
  }

  if (!apiKey?.trim()) {
    throw {
      code: 'missing_api_key',
      message: `Image API key is not configured for profile '${cfg.profile_id}'.`,
    };
  }

  const url = `${cfg.base_url.trim().replace(/\/+$/, '')}/images/generations`;
  const size = `${cfg.width}x${cfg.height}`;
  const model = cfg.model.trim() || 'gpt-image-1';

  let resp: Response;
  try {
    resp = await fetch(url, {
      method: 'POST',
      headers: {
        'Content-Type': 'application/json',
        Authorization: `Bearer ${apiKey.trim()}`,
      },
      body: JSON.stringify({
        model,
        prompt,
        n: 1,
        size,
        response_format: 'b64_json',
      }),
      signal,
    });
  } catch (err) {
    if (err instanceof DOMException && err.name === 'AbortError') {
      throw { code: 'cancelled', message: 'Scene art generation cancelled.' };
    }
    throw {
      code: 'image_art_error',
      message: `Could not reach image endpoint ${cfg.base_url}. Check network and CORS support.`,
    };
  }

  if (!resp.ok) {
    const errText = await resp.text().catch(() => '');
    throw {
      code: 'image_art_error',
      message: `Image provider returned HTTP ${resp.status}: ${errText.slice(0, 260)}`,
    };
  }

  const payload = (await resp.json()) as {
    data?: Array<{ b64_json?: string; url?: string }>;
  };
  const first = payload.data?.[0];
  let dataUrl: string;
  let mimeType = 'image/png';

  if (first?.b64_json) {
    dataUrl = `data:image/png;base64,${first.b64_json}`;
  } else if (first?.url) {
    const imgResp = await fetch(first.url, { signal });
    if (!imgResp.ok) {
      throw { code: 'image_art_error', message: 'Failed to download generated image URL.' };
    }
    const blob = await imgResp.blob();
    mimeType = blob.type || 'image/png';
    dataUrl = await blobToDataUrl(blob);
  } else {
    throw { code: 'image_art_error', message: 'Image provider response contained no image data.' };
  }

  const now = Math.floor(Date.now() / 1000);
  const byteLen = Math.floor((dataUrl.length * 3) / 4);
  await db.putSceneArt({
    prompt_hash: hash,
    prompt,
    negative_prompt: cfg.negative_prompt,
    provider_kind: cfg.provider_kind,
    model,
    width: cfg.width,
    height: cfg.height,
    mime_type: mimeType,
    data_url: dataUrl,
    byte_len: byteLen,
    created_at: now,
    last_accessed_at: now,
  });

  return {
    prompt_hash: hash,
    prompt,
    data_url: dataUrl,
    from_cache: false,
    provider_kind: cfg.provider_kind,
    width: cfg.width,
    height: cfg.height,
    byte_len: byteLen,
  };
}

function blobToDataUrl(blob: Blob): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onloadend = () => {
      if (typeof reader.result === 'string') resolve(reader.result);
      else reject(new Error('Failed to encode image blob as data URL'));
    };
    reader.onerror = () => reject(reader.error ?? new Error('FileReader error'));
    reader.readAsDataURL(blob);
  });
}

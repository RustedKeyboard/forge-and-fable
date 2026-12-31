import type { AppSettings, PricingRates, UsageStats } from '../../types/ipc';
import type { ChatMessage } from './promptBuilder';
import { estimateTokens } from './rulesEngine';
import { stripMarkdownJsonFences, stripThinkingBlocks } from './streamParser';

export interface LlmStreamResult {
  rawText: string;
  usage: UsageStats;
}

export interface LlmCompletionResult {
  text: string;
  usage: UsageStats;
}

export function emptyUsage(): UsageStats {
  return {
    prompt_tokens: 0,
    completion_tokens: 0,
    total_tokens: 0,
    estimated_cost_usd: null,
    usage_estimated: false,
  };
}

export function mergeUsage(a: UsageStats, b: UsageStats): UsageStats {
  const costA = a.estimated_cost_usd ?? 0;
  const costB = b.estimated_cost_usd ?? 0;
  const hasCost = a.estimated_cost_usd !== null || b.estimated_cost_usd !== null;
  return {
    prompt_tokens: a.prompt_tokens + b.prompt_tokens,
    completion_tokens: a.completion_tokens + b.completion_tokens,
    total_tokens: a.total_tokens + b.total_tokens,
    estimated_cost_usd: hasCost ? costA + costB : null,
    usage_estimated: a.usage_estimated || b.usage_estimated,
  };
}

export function computeUsageCost(
  promptTokens: number,
  completionTokens: number,
  pricing: PricingRates | null,
): number | null {
  if (!pricing) return null;
  const inCost = (promptTokens / 1_000_000) * pricing.input_usd_per_million;
  const outCost = (completionTokens / 1_000_000) * pricing.output_usd_per_million;
  return inCost + outCost;
}

function endpointUrl(baseUrl: string): string {
  const trimmed = baseUrl.trim().replace(/\/+$/, '');
  if (!trimmed.startsWith('http://') && !trimmed.startsWith('https://')) {
    throw {
      code: 'invalid_config',
      message: 'Provider Base URL must start with https:// (or http:// for local testing).',
    };
  }
  return `${trimmed}/chat/completions`;
}

function buildHeaders(baseUrl: string, apiKey: string | null): Record<string, string> {
  const headers: Record<string, string> = {
    'Content-Type': 'application/json',
  };
  const key = apiKey?.trim();
  if (key) {
    headers.Authorization = `Bearer ${key}`;
  }
  if (baseUrl.toLowerCase().includes('openrouter.ai')) {
    headers['HTTP-Referer'] =
      typeof window !== 'undefined' && window.location?.origin
        ? window.location.origin
        : 'https://forge-and-fable.app';
    headers['X-Title'] = 'Forge & Fable';
  }
  return headers;
}

function friendlyFetchError(err: unknown, baseUrl: string): { code: string; message: string } {
  if (err && typeof err === 'object' && 'code' in err && 'message' in err) {
    return err as { code: string; message: string };
  }
  if (err instanceof DOMException && err.name === 'AbortError') {
    return { code: 'cancelled', message: 'Generation cancelled.' };
  }
  const msg = err instanceof Error ? err.message : String(err);
  const isHttpsPage =
    typeof window !== 'undefined' && window.location?.protocol === 'https:';
  if (isHttpsPage && baseUrl.trim().toLowerCase().startsWith('http://')) {
    return {
      code: 'mixed_content_blocked',
      message:
        'iOS Safari blocks HTTP requests from an HTTPS PWA. Use an HTTPS provider endpoint (such as OpenRouter, Gemini, OpenAI, or Groq).',
    };
  }
  if (/failed to fetch|load failed|networkerror/i.test(msg)) {
    return {
      code: 'network_or_cors_error',
      message: `Could not reach ${baseUrl}. Check your internet connection, API endpoint URL, and that the provider allows browser CORS requests (OpenRouter, OpenAI, Gemini, and Groq work directly in iOS Safari).`,
    };
  }
  return { code: 'llm_error', message: msg };
}

function extractUsageFromRaw(
  rawUsage: { prompt_tokens?: number; completion_tokens?: number; total_tokens?: number } | null | undefined,
  messages: ChatMessage[],
  outputText: string,
  pricing: PricingRates | null,
): UsageStats {
  if (rawUsage && (rawUsage.prompt_tokens || rawUsage.completion_tokens)) {
    const pt = rawUsage.prompt_tokens ?? 0;
    const ct = rawUsage.completion_tokens ?? 0;
    const tt = rawUsage.total_tokens ?? pt + ct;
    return {
      prompt_tokens: pt,
      completion_tokens: ct,
      total_tokens: tt,
      estimated_cost_usd: computeUsageCost(pt, ct, pricing),
      usage_estimated: false,
    };
  }
  const pt = messages.reduce((sum, m) => sum + estimateTokens(m.content), 0);
  const ct = estimateTokens(outputText);
  return {
    prompt_tokens: pt,
    completion_tokens: ct,
    total_tokens: pt + ct,
    estimated_cost_usd: computeUsageCost(pt, ct, pricing),
    usage_estimated: true,
  };
}

function validateProviderReady(settings: AppSettings, apiKey: string | null): void {
  if (settings.provider_kind === 'local_llama_cpp' || settings.provider_kind === 'mobile_npu') {
    throw {
      code: 'not_supported_on_web',
      message:
        'On-device native GGUF models are only available in the Desktop/Android app. Choose an OpenAI-Compatible BYOK provider in Settings.',
    };
  }
  const base = settings.base_url.trim();
  const isLocal = base.startsWith('http://localhost') || base.startsWith('http://127.0.0.1');
  if (!isLocal && !apiKey?.trim()) {
    throw {
      code: 'missing_api_key',
      message:
        'No API key configured for this provider profile. Open Settings → Providers & Keys to add your BYOK API key.',
    };
  }
  if (!settings.model.trim()) {
    throw { code: 'invalid_config', message: 'Model name cannot be empty in Settings.' };
  }
}

export async function streamChatCompletion(params: {
  settings: AppSettings;
  apiKey: string | null;
  messages: ChatMessage[];
  temperature?: number;
  maxTokens?: number;
  signal: AbortSignal;
  onToken: (chunk: string) => void;
}): Promise<LlmStreamResult> {
  const { settings, apiKey, messages, signal, onToken } = params;
  validateProviderReady(settings, apiKey);

  const url = endpointUrl(settings.base_url);
  const headers = buildHeaders(settings.base_url, apiKey);

  const doFetch = async (includeUsage: boolean): Promise<Response> => {
    const body: Record<string, unknown> = {
      model: settings.model.trim(),
      messages,
      stream: true,
      temperature: params.temperature ?? settings.temperature,
      max_tokens: params.maxTokens ?? settings.max_tokens,
    };
    if (includeUsage) {
      body.stream_options = { include_usage: true };
    }
    try {
      return await fetch(url, {
        method: 'POST',
        headers,
        body: JSON.stringify(body),
        signal,
      });
    } catch (err) {
      throw friendlyFetchError(err, settings.base_url);
    }
  };

  let resp = await doFetch(true);
  if (resp.status === 400 || resp.status === 422) {
    // Some OpenAI-compatible gateways reject stream_options; retry cleanly without it.
    const errBody = await resp.text().catch(() => '');
    if (/stream_options|include_usage|unknown field|extra_forbidden/i.test(errBody)) {
      resp = await doFetch(false);
    } else {
      throw {
        code: 'llm_http_error',
        message: `Provider returned HTTP ${resp.status}: ${errBody.slice(0, 280)}`,
      };
    }
  }

  if (!resp.ok) {
    const errBody = await resp.text().catch(() => '');
    throw {
      code: resp.status === 401 || resp.status === 403 ? 'auth_error' : 'llm_http_error',
      message: `Provider returned HTTP ${resp.status}: ${errBody.slice(0, 280) || resp.statusText}`,
    };
  }

  if (!resp.body) {
    // Fallback if a proxy returned non-streaming JSON despite stream: true
    const data = (await resp.json()) as {
      choices?: Array<{ message?: { content?: string } }>;
      usage?: { prompt_tokens?: number; completion_tokens?: number; total_tokens?: number };
    };
    const text = data.choices?.[0]?.message?.content ?? '';
    if (text) onToken(text);
    return {
      rawText: text,
      usage: extractUsageFromRaw(data.usage, messages, text, settings.pricing),
    };
  }

  const reader = resp.body.getReader();
  const decoder = new TextDecoder('utf-8');
  let lineBuffer = '';
  let rawText = '';
  let capturedUsage:
    | { prompt_tokens?: number; completion_tokens?: number; total_tokens?: number }
    | null = null;

  try {
    while (true) {
      const { value, done } = await reader.read();
      if (done) break;
      lineBuffer += decoder.decode(value, { stream: true });

      let nlIdx = lineBuffer.indexOf('\n');
      while (nlIdx !== -1) {
        const line = lineBuffer.slice(0, nlIdx).trim();
        lineBuffer = lineBuffer.slice(nlIdx + 1);

        if (line.startsWith('data:')) {
          const payload = line.slice(5).trim();
          if (payload && payload !== '[DONE]') {
            try {
              const parsed = JSON.parse(payload) as {
                choices?: Array<{ delta?: { content?: string | null } }>;
                usage?: {
                  prompt_tokens?: number;
                  completion_tokens?: number;
                  total_tokens?: number;
                };
              };
              if (parsed.usage) capturedUsage = parsed.usage;
              const delta = parsed.choices?.[0]?.delta?.content;
              if (typeof delta === 'string' && delta.length > 0) {
                rawText += delta;
                onToken(delta);
              }
            } catch {
              // Ignore partial or keepalive SSE comment frames
            }
          }
        }
        nlIdx = lineBuffer.indexOf('\n');
      }
    }
  } catch (err) {
    throw friendlyFetchError(err, settings.base_url);
  } finally {
    reader.releaseLock();
  }

  return {
    rawText,
    usage: extractUsageFromRaw(capturedUsage, messages, rawText, settings.pricing),
  };
}

export async function completeChatJson(params: {
  settings: AppSettings;
  apiKey: string | null;
  messages: ChatMessage[];
  temperature?: number;
  maxTokens?: number;
  signal: AbortSignal;
}): Promise<LlmCompletionResult> {
  const { settings, apiKey, messages, signal } = params;
  validateProviderReady(settings, apiKey);

  const url = endpointUrl(settings.base_url);
  const headers = buildHeaders(settings.base_url, apiKey);

  const doFetch = async (withJsonMode: boolean): Promise<Response> => {
    const body: Record<string, unknown> = {
      model: settings.model.trim(),
      messages,
      stream: false,
      temperature: params.temperature ?? 0.3,
      max_tokens: params.maxTokens ?? settings.repair_max_tokens,
    };
    if (withJsonMode) {
      body.response_format = { type: 'json_object' };
    }
    try {
      return await fetch(url, {
        method: 'POST',
        headers,
        body: JSON.stringify(body),
        signal,
      });
    } catch (err) {
      throw friendlyFetchError(err, settings.base_url);
    }
  };

  let resp = await doFetch(true);
  if (resp.status === 400 || resp.status === 422) {
    const errText = await resp.text().catch(() => '');
    if (/response_format|json_object/i.test(errText)) {
      resp = await doFetch(false);
    } else {
      throw {
        code: 'llm_http_error',
        message: `Provider returned HTTP ${resp.status}: ${errText.slice(0, 280)}`,
      };
    }
  }

  if (!resp.ok) {
    const errText = await resp.text().catch(() => '');
    throw {
      code: resp.status === 401 || resp.status === 403 ? 'auth_error' : 'llm_http_error',
      message: `Provider returned HTTP ${resp.status}: ${errText.slice(0, 280) || resp.statusText}`,
    };
  }

  const data = (await resp.json()) as {
    choices?: Array<{ message?: { content?: string } }>;
    usage?: { prompt_tokens?: number; completion_tokens?: number; total_tokens?: number };
  };
  const raw = data.choices?.[0]?.message?.content ?? '';
  const cleaned = stripMarkdownJsonFences(stripThinkingBlocks(raw));
  return {
    text: cleaned,
    usage: extractUsageFromRaw(data.usage, messages, raw, settings.pricing),
  };
}

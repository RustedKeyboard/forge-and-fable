import { useEffect, useState } from 'react';
import {
  CheckCircle2,
  Database,
  Dices,
  Download,
  Image as ImageIcon,
  KeyRound,
  Save,
  Settings,
  Smartphone,
  Trash2,
  Upload,
  Users,
  Volume2,
  X,
} from 'lucide-react';
import type {
  AppSettings,
  CampaignState,
  ImageProviderKind,
  LlmProviderKind,
  LocalAcceleratorPreference,
  NatDiagnosticReport,
  PublicSettingsView,
  SceneArtCacheStats,
} from '../../types/ipc';
import { formatError } from '../../lib/srd';
import { api } from '../../lib/tauri';
import {
  getPersistentStorageStatus,
  isIosDevice,
  isPwaStandalone,
  isTauriRuntime,
  supportsNativeLocalModels,
  supportsNativeMultiplayer,
  supportsWebShareFiles,
  type PersistentStorageStatus,
} from '../../lib/pwa/platform';
import { audioEngine } from '../../lib/audioEngine';
import { MobileModelsPanel } from './MobileModelsPanel';
import { LocalImageModelsPanel } from './LocalImageModelsPanel';
import { OnDeviceArtRuntimeCard } from './OnDeviceArtRuntimeCard';
import { NatDiagnosticsBadge } from '../multiplayer/NatDiagnosticsBadge';

export type SettingsTab = 'providers' | 'audio_art' | 'mobile_models' | 'multiplayer' | 'backup';

const DEFAULT_NOSTR_RELAYS = [
  'wss://relay.damus.io',
  'wss://nos.lol',
  'wss://relay.primal.net',
];

const DEFAULT_IROH_RELAY_URL = 'https://ffrelay.rustedkeyboard.com/';

interface SettingsModalProps {
  activeCampaign: CampaignState | null;
  initialTab?: SettingsTab;
  onClose: () => void;
  onSettingsUpdated: (view: PublicSettingsView) => void;
  onCampaignImported: (campaignId: string) => Promise<void>;
}

const PROVIDER_PRESETS = [
  {
    label: 'Local Ollama',
    kind: 'ollama' as LlmProviderKind,
    baseUrl: 'http://localhost:11434/v1',
    model: 'llama3.1:8b',
    inPrice: '',
    outPrice: '',
  },
  {
    label: 'OpenAI (GPT-4o mini)',
    kind: 'open_ai_compatible' as LlmProviderKind,
    baseUrl: 'https://api.openai.com/v1',
    model: 'gpt-4o-mini',
    inPrice: '0.15',
    outPrice: '0.60',
  },
  {
    label: 'Gemini OpenAI Endpoint',
    kind: 'open_ai_compatible' as LlmProviderKind,
    baseUrl: 'https://generativelanguage.googleapis.com/v1beta/openai',
    model: 'gemini-2.5-flash',
    inPrice: '0.15',
    outPrice: '0.60',
  },
  {
    label: 'OpenRouter',
    kind: 'open_ai_compatible' as LlmProviderKind,
    baseUrl: 'https://openrouter.ai/api/v1',
    model: 'google/gemini-2.5-flash',
    inPrice: '0.15',
    outPrice: '0.60',
  },
  {
    label: 'Groq (Llama 3.3 70B)',
    kind: 'open_ai_compatible' as LlmProviderKind,
    baseUrl: 'https://api.groq.com/openai/v1',
    model: 'llama-3.3-70b-versatile',
    inPrice: '0.59',
    outPrice: '0.79',
  },
];

export function SettingsModal({
  activeCampaign,
  initialTab = 'providers',
  onClose,
  onSettingsUpdated,
  onCampaignImported,
}: SettingsModalProps) {
  const [activeTab, setActiveTab] = useState<SettingsTab>(initialTab);
  const [view, setView] = useState<PublicSettingsView | null>(null);
  const [draft, setDraft] = useState<AppSettings | null>(null);
  const [inputPrice, setInputPrice] = useState('');
  const [outputPrice, setOutputPrice] = useState('');

  // SecretStore API Key (LLM + BYOK Image Art)
  const [apiKeyInput, setApiKeyInput] = useState('');
  const [savingKey, setSavingKey] = useState(false);
  const [imageApiKeyInput, setImageApiKeyInput] = useState('');
  const [savingImageKey, setSavingImageKey] = useState(false);
  const [artCacheStats, setArtCacheStats] = useState<SceneArtCacheStats | null>(null);
  const [clearingCache, setClearingCache] = useState(false);

  // Multiplayer settings + NAT/relay test state
  const [nostrRelaysText, setNostrRelaysText] = useState('');
  const [natReport, setNatReport] = useState<NatDiagnosticReport | null>(null);
  const [natTesting, setNatTesting] = useState(false);

  // Export / Import
  const [exportMessage, setExportMessage] = useState<string | null>(null);
  const [importJson, setImportJson] = useState('');
  const [importStrategy, setImportStrategy] = useState<'fail_if_exists' | 'clone_with_new_id'>(
    'clone_with_new_id',
  );
  const [cloneId, setCloneId] = useState(`camp_import_${Date.now().toString(36)}`);
  const [importing, setImporting] = useState(false);

  const [saving, setSaving] = useState(false);
  const [status, setStatus] = useState<string | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [storageStatus, setStorageStatus] = useState<PersistentStorageStatus | null>(null);

  const nativeRuntime = isTauriRuntime();
  const visibleTabs = (
    [
      { id: 'providers', label: 'Providers & Keys', icon: KeyRound, show: true },
      { id: 'audio_art', label: 'Audio & Art', icon: Volume2, show: true },
      { id: 'mobile_models', label: 'On-Device Models', icon: Smartphone, show: supportsNativeLocalModels() },
      { id: 'multiplayer', label: 'Multiplayer P2P', icon: Users, show: supportsNativeMultiplayer() },
      { id: 'backup', label: 'Export & Backup', icon: Database, show: true },
    ] as const
  ).filter((t) => t.show);

  useEffect(() => {
    if (!visibleTabs.some((t) => t.id === activeTab)) {
      setActiveTab('providers');
    }
  }, [activeTab]);

  useEffect(() => {
    if (!nativeRuntime) {
      void getPersistentStorageStatus().then(setStorageStatus);
    }
  }, [nativeRuntime]);

  useEffect(() => {
    Promise.all([
      api.getAppSettings(),
      api.getSceneArtCacheStats().catch(() => null),
      api.getMultiplayerStatus().catch(() => null),
    ])
      .then(([res, stats, mpStatus]) => {
        setView(res);
        setDraft(res.settings);
        setArtCacheStats(stats);
        setNostrRelaysText(res.settings.multiplayer.nostr_relays.join('\n'));
        setNatReport(mpStatus?.nat_report ?? null);
        setInputPrice(
          res.settings.pricing ? String(res.settings.pricing.input_usd_per_million) : '',
        );
        setOutputPrice(
          res.settings.pricing ? String(res.settings.pricing.output_usd_per_million) : '',
        );
      })
      .catch((err) => setError(formatError(err)));
  }, []);

  function applyPreset(preset: (typeof PROVIDER_PRESETS)[number]) {
    if (!draft) return;
    setDraft({
      ...draft,
      provider_kind: preset.kind,
      base_url: preset.baseUrl,
      model: preset.model,
    });
    setInputPrice(preset.inPrice);
    setOutputPrice(preset.outPrice);
  }

  async function handleSaveSettings(e: React.FormEvent) {
    e.preventDefault();
    if (!draft) return;
    setError(null);
    setStatus(null);
    setSaving(true);
    try {
      const parsedIn = parseFloat(inputPrice);
      const parsedOut = parseFloat(outputPrice);
      const pricing =
        !Number.isNaN(parsedIn) && !Number.isNaN(parsedOut) && (parsedIn > 0 || parsedOut > 0)
          ? { input_usd_per_million: parsedIn, output_usd_per_million: parsedOut }
          : null;
      const nostrRelays = nostrRelaysText
        .split(/\r?\n/)
        .map((s) => s.trim())
        .filter(Boolean);
      const updated = await api.updateAppSettings({
        ...draft,
        pricing,
        multiplayer: {
          ...draft.multiplayer,
          nostr_relays: nostrRelays,
          relay_url: draft.multiplayer.relay_url.trim(),
        },
      });
      setView(updated);
      setDraft(updated.settings);
      setNostrRelaysText(updated.settings.multiplayer.nostr_relays.join('\n'));
      onSettingsUpdated(updated);
      setStatus('Settings saved securely.');
    } catch (err) {
      setError(formatError(err));
    } finally {
      setSaving(false);
    }
  }

  async function handleSaveKey() {
    if (!draft || !apiKeyInput.trim()) return;
    setError(null);
    setSavingKey(true);
    try {
      await api.setProviderApiKey(draft.profile_id, apiKeyInput.trim());
      setApiKeyInput('');
      const refreshed = await api.getAppSettings();
      setView(refreshed);
      onSettingsUpdated(refreshed);
      setStatus(`API key stored in ${refreshed.secret_store_backend}.`);
    } catch (err) {
      setError(formatError(err));
    } finally {
      setSavingKey(false);
    }
  }

  async function handleDeleteKey() {
    if (!draft) return;
    setError(null);
    setSavingKey(true);
    try {
      await api.deleteProviderApiKey(draft.profile_id);
      const refreshed = await api.getAppSettings();
      setView(refreshed);
      onSettingsUpdated(refreshed);
      setStatus('API key removed from SecretStore.');
    } catch (err) {
      setError(formatError(err));
    } finally {
      setSavingKey(false);
    }
  }

  async function handleSaveImageKey() {
    if (!draft || !imageApiKeyInput.trim()) return;
    setError(null);
    setSavingImageKey(true);
    try {
      await api.setImageApiKey(draft.image_art.profile_id, imageApiKeyInput.trim());
      setImageApiKeyInput('');
      const refreshed = await api.getAppSettings();
      setView(refreshed);
      onSettingsUpdated(refreshed);
      setStatus(`Image API key stored in ${refreshed.secret_store_backend}.`);
    } catch (err) {
      setError(formatError(err));
    } finally {
      setSavingImageKey(false);
    }
  }

  async function handleDeleteImageKey() {
    if (!draft) return;
    setError(null);
    setSavingImageKey(true);
    try {
      await api.deleteImageApiKey(draft.image_art.profile_id);
      const refreshed = await api.getAppSettings();
      setView(refreshed);
      onSettingsUpdated(refreshed);
      setStatus('Image API key removed from SecretStore.');
    } catch (err) {
      setError(formatError(err));
    } finally {
      setSavingImageKey(false);
    }
  }

  async function handleClearArtCache() {
    setError(null);
    setClearingCache(true);
    try {
      const removed = await api.clearSceneArtCache();
      setArtCacheStats(await api.getSceneArtCacheStats());
      setStatus(`Cleared ${removed} cached PNG illustration(s) from SQLite.`);
    } catch (err) {
      setError(formatError(err));
    } finally {
      setClearingCache(false);
    }
  }

  function applyImagePreset(kind: ImageProviderKind) {
    if (!draft) return;
    if (kind === 'disabled') {
      setDraft({
        ...draft,
        image_art: { ...draft.image_art, enabled: false, provider_kind: 'disabled' },
      });
    } else if (kind === 'automatic1111_forge') {
      setDraft({
        ...draft,
        image_art: {
          ...draft.image_art,
          enabled: true,
          provider_kind: 'automatic1111_forge',
          base_url: 'http://127.0.0.1:7860',
          width: 768,
          height: 448,
        },
      });
    } else if (kind === 'local_on_device') {
      setDraft({
        ...draft,
        image_art: {
          ...draft.image_art,
          enabled: true,
          provider_kind: 'local_on_device',
          model: draft.image_art.model || 'sd_turbo_q4_0',
          width: 512,
          height: 384,
          steps: 4,
          cfg_scale: 1.0,
          vae_tiling: true,
          evict_llm_before_generation: true,
        },
      });
    } else if (kind === 'comfy_ui') {
      setDraft({
        ...draft,
        image_art: {
          ...draft.image_art,
          enabled: true,
          provider_kind: 'comfy_ui',
          base_url: 'http://127.0.0.1:8188',
          width: 768,
          height: 448,
        },
      });
    } else {
      setDraft({
        ...draft,
        image_art: {
          ...draft.image_art,
          enabled: true,
          provider_kind: 'open_ai_compatible',
          base_url: 'https://api.openai.com/v1',
          model: 'gpt-image-1',
          width: 1024,
          height: 1024,
        },
      });
    }
  }

  async function handleExport() {
    if (!activeCampaign) return;
    setError(null);
    setExportMessage(null);
    try {
      const res = await api.exportCampaignBundle({
        campaign_id: activeCampaign.campaign_id,
        write_to_exports_dir: true,
      });
      const filename = `${activeCampaign.campaign_id}.fable.json`;
      const blob = new Blob([res.bundle_json], { type: 'application/json' });

      // Prefer native iOS Share Sheet ("Save to Files" / iCloud Drive / AirDrop) on mobile web
      if (!nativeRuntime && supportsWebShareFiles()) {
        const file = new File([blob], filename, { type: 'application/json' });
        try {
          if (navigator.canShare({ files: [file] })) {
            await navigator.share({
              files: [file],
              title: `${activeCampaign.title} — Forge & Fable Backup`,
            });
            setExportMessage(`Shared ${filename} via iOS Share Sheet.`);
            return;
          }
        } catch (shareErr) {
          if (shareErr instanceof DOMException && shareErr.name === 'AbortError') {
            return;
          }
          // Fall through to standard browser download
        }
      }

      const url = URL.createObjectURL(blob);
      const a = document.createElement('a');
      a.href = url;
      a.download = filename;
      a.click();
      URL.revokeObjectURL(url);
      setExportMessage(
        res.written_path
          ? `Exported to ${res.written_path} and downloaded.`
          : `Campaign bundle downloaded as ${filename}.`,
      );
    } catch (err) {
      setError(formatError(err));
    }
  }

  function handleFileUpload(e: React.ChangeEvent<HTMLInputElement>) {
    const file = e.target.files?.[0];
    if (!file) return;
    const reader = new FileReader();
    reader.onload = () => {
      if (typeof reader.result === 'string') {
        setImportJson(reader.result);
      }
    };
    reader.readAsText(file);
  }

  async function handleImport() {
    if (!importJson.trim()) return;
    setError(null);
    setImporting(true);
    try {
      const res = await api.importCampaignBundle({
        bundle_json: importJson,
        strategy:
          importStrategy === 'fail_if_exists'
            ? { mode: 'fail_if_exists' }
            : { mode: 'clone_with_new_id', new_campaign_id: cloneId.trim() || `camp_${Date.now()}` },
      });
      setImportJson('');
      setStatus(`Imported campaign '${res.imported_campaign_id}'.`);
      await onCampaignImported(res.imported_campaign_id);
    } catch (err) {
      setError(formatError(err));
    } finally {
      setImporting(false);
    }
  }

  return (
    <div className="sm-safe-modal-overlay fixed inset-0 z-50 flex items-center justify-center bg-black/75 p-0 backdrop-blur-sm">
      <div className="flex h-[100dvh] w-full flex-col overflow-hidden border-obsidian-700 bg-obsidian-900 shadow-2xl sm:h-auto sm:max-h-[min(90dvh,100%)] sm:max-w-3xl sm:rounded-2xl sm:border">
        <div className="safe-top-lg safe-x sm-modal-header-pad flex items-center justify-between border-b border-obsidian-700 py-3">
          <div className="flex items-center gap-2 min-w-0">
            <Settings className="h-5 w-5 shrink-0 text-amber-400" />
            <h2 className="truncate font-serif text-base font-bold text-parchment-50 sm:text-lg">
              {nativeRuntime ? 'Settings & On-Device Models' : 'Settings'}
            </h2>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label="Close settings"
            className="touch-target flex items-center justify-center rounded-lg p-1.5 text-parchment-400 hover:bg-obsidian-800 hover:text-parchment-100"
          >
            <X className="h-4 w-4" />
          </button>
        </div>

        {/* Mobile-Friendly Settings Tabs */}
        <div className="safe-x sm-modal-tabs-pad flex items-center gap-1 overflow-x-auto border-b border-obsidian-800 bg-obsidian-950/70 py-2 text-xs">
          {visibleTabs.map(({ id, label, icon: Icon }) => (
            <button
              key={id}
              type="button"
              onClick={() => setActiveTab(id)}
              className={`inline-flex shrink-0 items-center gap-1.5 rounded-lg px-3 py-2 font-medium transition ${
                activeTab === id
                  ? 'bg-obsidian-800 text-amber-300 shadow-sm'
                  : 'text-parchment-400 hover:text-parchment-100'
              }`}
            >
              <Icon className="h-3.5 w-3.5" />
              {label}
            </button>
          ))}
        </div>

        <div className="safe-bottom-lg safe-x sm-modal-body-pad flex-1 overflow-y-auto p-4 space-y-6 text-xs">
          {status && (
            <div className="flex items-center gap-2 rounded-lg border border-emerald-500/40 bg-emerald-500/10 px-3 py-2 text-emerald-200">
              <CheckCircle2 className="h-4 w-4 shrink-0" />
              {status}
            </div>
          )}
          {error && (
            <div className="rounded-lg border border-red-500/40 bg-red-950/60 px-3 py-2 text-red-200">
              {error}
            </div>
          )}

          {draft && view && activeTab === 'mobile_models' && (
            <MobileModelsPanel
              secretStoreBackend={view.secret_store_backend}
              onSettingsUpdated={(updated) => {
                setView(updated);
                setDraft(updated.settings);
                onSettingsUpdated(updated);
              }}
              onStatusMessage={(msg) => setStatus(msg || null)}
              onErrorMessage={(msg) => setError(msg || null)}
            />
          )}

          {draft &&
            view &&
            (activeTab === 'providers' ||
              activeTab === 'audio_art' ||
              activeTab === 'multiplayer') && (
            <>
              {activeTab === 'providers' && (
                <div className="space-y-2">
                  <div className="text-[11px] font-semibold uppercase tracking-wider text-parchment-400">
                    Quick Provider Presets
                  </div>
                  <div className="flex flex-wrap gap-1.5">
                    {PROVIDER_PRESETS.filter((p) => nativeRuntime || p.kind !== 'ollama').map((p) => (
                      <button
                        key={p.label}
                        type="button"
                        onClick={() => applyPreset(p)}
                        className="rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-200 hover:border-amber-500/50 hover:text-amber-200"
                      >
                        {p.label}
                      </button>
                    ))}
                  </div>
                  {!nativeRuntime && (
                    <p className="text-[11px] text-parchment-400 leading-relaxed">
                      In iOS/Web PWA mode, requests stream directly from your browser over HTTPS.
                      Choose a CORS-enabled OpenAI-compatible provider (OpenRouter, Gemini, OpenAI,
                      or Groq) and save your API key below.
                    </p>
                  )}
                </div>
              )}

              {/* LLM + Audio/Art Configuration Form */}
              <form onSubmit={handleSaveSettings} className="space-y-3">
                {activeTab === 'providers' && (
                  <>
                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <div>
                    <label className="text-parchment-400">Provider Kind</label>
                    <select
                      value={draft.provider_kind}
                      onChange={(e) =>
                        setDraft({ ...draft, provider_kind: e.target.value as LlmProviderKind })
                      }
                      className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-100"
                    >
                      {nativeRuntime && <option value="ollama">Local Ollama</option>}
                      <option value="open_ai_compatible">OpenAI-Compatible (BYOK)</option>
                      {nativeRuntime && (
                        <option value="local_llama_cpp">Local llama.cpp (On-Device GGUF)</option>
                      )}
                      {nativeRuntime && (
                        <option value="mobile_npu">
                          Mobile NPU (Snapdragon Hexagon / Auto Fallback)
                        </option>
                      )}
                    </select>
                  </div>
                  <div>
                    <label className="text-parchment-400">Model Identifier</label>
                    <input
                      type="text"
                      value={draft.model}
                      onChange={(e) => setDraft({ ...draft, model: e.target.value })}
                      className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 font-mono text-parchment-100"
                    />
                  </div>
                </div>

                {draft.local_model_path && (
                  <div className="rounded-lg border border-amber-500/30 bg-amber-500/10 px-3 py-2 font-mono text-[11px] text-amber-200 break-all">
                    Local GGUF: {draft.local_model_path}
                  </div>
                )}

                {nativeRuntime &&
                  (draft.provider_kind === 'local_llama_cpp' ||
                    draft.provider_kind === 'mobile_npu') && (
                    <div className="grid grid-cols-1 gap-3 rounded-xl border border-obsidian-700 bg-obsidian-950/60 p-3 sm:grid-cols-2">
                      <div>
                        <label className="text-parchment-400">On-Device Accelerator</label>
                        <select
                          value={draft.local_accelerator}
                          onChange={(e) =>
                            setDraft({
                              ...draft,
                              local_accelerator: e.target.value as LocalAcceleratorPreference,
                            })
                          }
                          className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-100"
                        >
                          <option value="auto">Auto (NPU → GPU → CPU)</option>
                          <option value="npu">Prefer NPU (Snapdragon Hexagon)</option>
                          <option value="gpu">Prefer GPU (Vulkan / OpenCL / Metal)</option>
                          <option value="cpu">CPU Only (0 offload layers)</option>
                        </select>
                      </div>
                      <div>
                        <label className="text-parchment-400">
                          Offloaded Layers (blank = Auto)
                        </label>
                        <input
                          type="number"
                          min="0"
                          max="999"
                          placeholder="Auto (all layers on NPU/GPU)"
                          value={draft.local_gpu_layers ?? ''}
                          onChange={(e) => {
                            const raw = e.target.value.trim();
                            if (!raw) {
                              setDraft({ ...draft, local_gpu_layers: null });
                            } else {
                              const parsed = Math.max(0, Math.min(999, Math.floor(Number(raw))));
                              setDraft({
                                ...draft,
                                local_gpu_layers: Number.isNaN(parsed) ? null : parsed,
                              });
                            }
                          }}
                          className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 font-mono text-parchment-100"
                        />
                      </div>
                    </div>
                  )}

                {(draft.provider_kind === 'ollama' ||
                  draft.provider_kind === 'open_ai_compatible') && (
                  <div>
                    <label className="text-parchment-400">API Base URL</label>
                    <input
                      type="text"
                      value={draft.base_url}
                      onChange={(e) => setDraft({ ...draft, base_url: e.target.value })}
                      className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 font-mono text-parchment-100"
                    />
                  </div>
                )}

                <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
                  <div>
                    <label className="text-parchment-400">Temperature</label>
                    <input
                      type="number"
                      step="0.05"
                      min="0"
                      max="2"
                      value={draft.temperature}
                      onChange={(e) =>
                        setDraft({ ...draft, temperature: Number(e.target.value) })
                      }
                      className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2 py-1.5 font-mono text-parchment-100"
                    />
                  </div>
                  <div>
                    <label className="text-parchment-400">Max Tokens</label>
                    <input
                      type="number"
                      min="64"
                      max="8192"
                      value={draft.max_tokens}
                      onChange={(e) =>
                        setDraft({ ...draft, max_tokens: Number(e.target.value) })
                      }
                      className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2 py-1.5 font-mono text-parchment-100"
                    />
                  </div>
                  <div>
                    <label className="text-parchment-400">Hot Window Turns</label>
                    <input
                      type="number"
                      min="1"
                      max="30"
                      value={draft.hot_window_turns}
                      onChange={(e) =>
                        setDraft({ ...draft, hot_window_turns: Number(e.target.value) })
                      }
                      className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2 py-1.5 font-mono text-parchment-100"
                    />
                  </div>
                  <div>
                    <label className="text-parchment-400">Timeout (sec)</label>
                    <input
                      type="number"
                      min="10"
                      max="600"
                      value={draft.timeout_secs}
                      onChange={(e) =>
                        setDraft({ ...draft, timeout_secs: Number(e.target.value) })
                      }
                      className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2 py-1.5 font-mono text-parchment-100"
                    />
                  </div>
                </div>

                {/* Pricing Rates */}
                <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                  <div>
                    <label className="text-parchment-400">
                      Input Price ($ / 1M tokens, optional)
                    </label>
                    <input
                      type="text"
                      value={inputPrice}
                      onChange={(e) => setInputPrice(e.target.value)}
                      placeholder="e.g., 0.15"
                      className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 font-mono text-parchment-100"
                    />
                  </div>
                  <div>
                    <label className="text-parchment-400">
                      Output Price ($ / 1M tokens, optional)
                    </label>
                    <input
                      type="text"
                      value={outputPrice}
                      onChange={(e) => setOutputPrice(e.target.value)}
                      placeholder="e.g., 0.60"
                      className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 font-mono text-parchment-100"
                    />
                  </div>
                </div>

                <label className="flex items-center gap-2 text-parchment-200 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={draft.enable_json_repair}
                    onChange={(e) =>
                      setDraft({ ...draft, enable_json_repair: e.target.checked })
                    }
                    className="accent-amber-500"
                  />
                  Enable retry-once JSON repair
                </label>
                  </>
                )}

                {activeTab === 'audio_art' && (
                  <>
                <div className="flex flex-wrap items-center gap-4">
                  <label className="flex items-center gap-2 text-parchment-200 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={draft.graphics_modular}
                      onChange={(e) =>
                        setDraft({ ...draft, graphics_modular: e.target.checked })
                      }
                      className="accent-amber-500"
                    />
                    Offline Modular Visuals Mode
                  </label>
                  <label className="flex items-center gap-2 text-parchment-200 cursor-pointer">
                    <input
                      type="checkbox"
                      checked={draft.audio.dice_3d_enabled}
                      onChange={(e) =>
                        setDraft({
                          ...draft,
                          audio: { ...draft.audio, dice_3d_enabled: e.target.checked },
                        })
                      }
                      className="accent-amber-500"
                    />
                    <Dices className="h-3.5 w-3.5 text-amber-400" />
                    WebGL 3D Dice Tray
                  </label>
                </div>

                {/* Audio & Tactile Polish Preferences */}
                <div className="rounded-xl border border-obsidian-700 bg-obsidian-950/70 p-3.5 space-y-2.5">
                  <div className="flex items-center justify-between">
                    <div className="flex items-center gap-1.5 font-semibold text-parchment-100">
                      <Volume2 className="h-4 w-4 text-amber-400" />
                      Web Audio SFX &amp; Biome Ambience
                    </div>
                    <label className="flex items-center gap-1.5 text-parchment-300 cursor-pointer">
                      <input
                        type="checkbox"
                        checked={draft.audio.muted}
                        onChange={(e) => {
                          const nextAudio = { ...draft.audio, muted: e.target.checked };
                          setDraft({ ...draft, audio: nextAudio });
                          audioEngine.updateSettings(nextAudio);
                        }}
                        className="accent-amber-500"
                      />
                      Mute All
                    </label>
                  </div>
                  <div className="grid grid-cols-1 gap-3 sm:grid-cols-3">
                    {(
                      [
                        { key: 'master_volume', label: 'Master' },
                        { key: 'ambience_volume', label: 'Biome Ambience' },
                        { key: 'sfx_volume', label: 'SFX & Dice' },
                      ] as const
                    ).map(({ key, label }) => (
                      <label key={key} className="block space-y-1">
                        <div className="flex justify-between text-[11px] text-parchment-400">
                          <span>{label}</span>
                          <span className="font-mono">{Math.round(draft.audio[key] * 100)}%</span>
                        </div>
                        <input
                          type="range"
                          min={0}
                          max={1}
                          step={0.05}
                          value={draft.audio[key]}
                          onChange={(e) => {
                            const nextAudio = {
                              ...draft.audio,
                              [key]: Number(e.target.value),
                              muted: false,
                            };
                            setDraft({ ...draft, audio: nextAudio });
                            audioEngine.updateSettings(nextAudio);
                          }}
                          className="w-full accent-amber-500"
                        />
                      </label>
                    ))}
                  </div>
                </div>

                {/* Optional Async AI Scene Art Hook (ComfyUI / Forge / BYOK) */}
                <div className="rounded-xl border border-obsidian-700 bg-obsidian-950/70 p-3.5 space-y-3">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex items-center gap-1.5 font-semibold text-parchment-100">
                      <ImageIcon className="h-4 w-4 text-amber-400" />
                      {nativeRuntime
                        ? 'Optional Async AI Scene Art (SQLite Prompt-Hash PNG Cache)'
                        : 'Optional BYOK AI Scene Art (IndexedDB Prompt-Hash Cache)'}
                    </div>
                    <label className="flex items-center gap-1.5 text-parchment-200 cursor-pointer">
                      <input
                        type="checkbox"
                        checked={draft.image_art.enabled}
                        onChange={(e) =>
                          setDraft({
                            ...draft,
                            image_art: {
                              ...draft.image_art,
                              enabled: e.target.checked,
                              provider_kind:
                                e.target.checked && draft.image_art.provider_kind === 'disabled'
                                  ? nativeRuntime
                                    ? 'automatic1111_forge'
                                    : 'open_ai_compatible'
                                  : draft.image_art.provider_kind,
                            },
                          })
                        }
                        className="accent-amber-500"
                      />
                      Enable AI Art Hook
                    </label>
                  </div>

                  <div className="flex flex-wrap gap-1.5">
                    {(
                      [
                        { kind: 'disabled', label: 'Offline Only', web: true },
                        { kind: 'local_on_device', label: 'On-Device SD (Offline)', web: false },
                        { kind: 'automatic1111_forge', label: 'Local Forge / A1111', web: false },
                        { kind: 'comfy_ui', label: 'Local ComfyUI', web: false },
                        { kind: 'open_ai_compatible', label: 'BYOK OpenAI Images', web: true },
                      ] as const
                    )
                      .filter((p) => nativeRuntime || p.web)
                      .map((p) => (
                      <button
                        key={p.kind}
                        type="button"
                        onClick={() => applyImagePreset(p.kind)}
                        className={`rounded-lg border px-2 py-1 text-[11px] transition ${
                          draft.image_art.provider_kind === p.kind
                            ? 'border-amber-500/60 bg-amber-500/15 text-amber-200'
                            : 'border-obsidian-700 bg-obsidian-900 text-parchment-300 hover:border-amber-500/40'
                        }`}
                      >
                        {p.label}
                      </button>
                    ))}
                  </div>

                  {draft.image_art.enabled && draft.image_art.provider_kind !== 'disabled' && (
                    <div className="space-y-2.5 pt-1">
                      {draft.image_art.provider_kind === 'local_on_device' ? (
                        <div className="space-y-2.5">
                          <OnDeviceArtRuntimeCard
                            autoSceneEnabled={draft.image_art.auto_generate_on_turn}
                            onToggleAutoScene={(enabled) =>
                              setDraft({
                                ...draft,
                                image_art: {
                                  ...draft.image_art,
                                  auto_generate_on_turn: enabled,
                                },
                              })
                            }
                          />
                          <LocalImageModelsPanel
                            onSettingsUpdated={(updated) => {
                              setView(updated);
                              setDraft(updated.settings);
                              onSettingsUpdated(updated);
                            }}
                            onStatusMessage={(msg) => setStatus(msg || null)}
                            onErrorMessage={(msg) => setError(msg || null)}
                          />
                          {draft.image_art.local_model_path && (
                            <div className="rounded-lg border border-amber-500/30 bg-amber-500/10 px-3 py-1.5 font-mono text-[10px] text-amber-200 break-all">
                              Active Checkpoint: {draft.image_art.local_model_path}
                              {draft.image_art.local_taesd_path
                                ? ` · TAESD: ${draft.image_art.local_taesd_path}`
                                : ''}
                            </div>
                          )}
                          <div className="flex flex-wrap items-center gap-4">
                            <label className="flex items-center gap-2 text-parchment-200 cursor-pointer">
                              <input
                                type="checkbox"
                                checked={draft.image_art.evict_llm_before_generation}
                                onChange={(e) =>
                                  setDraft({
                                    ...draft,
                                    image_art: {
                                      ...draft.image_art,
                                      evict_llm_before_generation: e.target.checked,
                                    },
                                  })
                                }
                                className="accent-amber-500"
                              />
                              Evict cached LLM before painting (prevents Android OOM)
                            </label>
                            <label className="flex items-center gap-2 text-parchment-200 cursor-pointer">
                              <input
                                type="checkbox"
                                checked={draft.image_art.vae_tiling}
                                onChange={(e) =>
                                  setDraft({
                                    ...draft,
                                    image_art: {
                                      ...draft.image_art,
                                      vae_tiling: e.target.checked,
                                    },
                                  })
                                }
                                className="accent-amber-500"
                              />
                              Tiled VAE decode (lower peak RAM)
                            </label>
                          </div>
                        </div>
                      ) : (
                      <div className="grid grid-cols-1 gap-2.5 sm:grid-cols-2">
                        <div>
                          <label className="text-parchment-400">Image Endpoint Base URL</label>
                          <input
                            type="text"
                            value={draft.image_art.base_url}
                            onChange={(e) =>
                              setDraft({
                                ...draft,
                                image_art: { ...draft.image_art, base_url: e.target.value },
                              })
                            }
                            className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-900 px-2.5 py-1.5 font-mono text-parchment-100"
                          />
                        </div>
                        <div>
                          <label className="text-parchment-400">
                            Model / Checkpoint (optional for Forge)
                          </label>
                          <input
                            type="text"
                            value={draft.image_art.model}
                            onChange={(e) =>
                              setDraft({
                                ...draft,
                                image_art: { ...draft.image_art, model: e.target.value },
                              })
                            }
                            placeholder={
                              draft.image_art.provider_kind === 'open_ai_compatible'
                                ? 'gpt-image-1'
                                : 'v1-5-pruned-emaonly.safetensors'
                            }
                            className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-900 px-2.5 py-1.5 font-mono text-parchment-100"
                          />
                        </div>
                      </div>
                      )}

                      <div className="grid grid-cols-2 gap-2.5 sm:grid-cols-4">
                        <div>
                          <label className="text-parchment-400">Width</label>
                          <input
                            type="number"
                            min={256}
                            max={1536}
                            step={64}
                            value={draft.image_art.width}
                            onChange={(e) =>
                              setDraft({
                                ...draft,
                                image_art: { ...draft.image_art, width: Number(e.target.value) },
                              })
                            }
                            className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-900 px-2 py-1 font-mono text-parchment-100"
                          />
                        </div>
                        <div>
                          <label className="text-parchment-400">Height</label>
                          <input
                            type="number"
                            min={256}
                            max={1536}
                            step={64}
                            value={draft.image_art.height}
                            onChange={(e) =>
                              setDraft({
                                ...draft,
                                image_art: { ...draft.image_art, height: Number(e.target.value) },
                              })
                            }
                            className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-900 px-2 py-1 font-mono text-parchment-100"
                          />
                        </div>
                        <div>
                          <label className="text-parchment-400">Steps</label>
                          <input
                            type="number"
                            min={1}
                            max={60}
                            value={draft.image_art.steps}
                            onChange={(e) =>
                              setDraft({
                                ...draft,
                                image_art: { ...draft.image_art, steps: Number(e.target.value) },
                              })
                            }
                            className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-900 px-2 py-1 font-mono text-parchment-100"
                          />
                        </div>
                        <div>
                          <label className="text-parchment-400">CFG Scale</label>
                          <input
                            type="number"
                            min={0}
                            max={20}
                            step={0.5}
                            value={draft.image_art.cfg_scale}
                            onChange={(e) =>
                              setDraft({
                                ...draft,
                                image_art: {
                                  ...draft.image_art,
                                  cfg_scale: Number(e.target.value),
                                },
                              })
                            }
                            className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-900 px-2 py-1 font-mono text-parchment-100"
                          />
                        </div>
                      </div>

                      <label className="flex items-center gap-2 text-parchment-200 cursor-pointer">
                        <input
                          type="checkbox"
                          checked={draft.image_art.auto_generate_on_turn}
                          onChange={(e) =>
                            setDraft({
                              ...draft,
                              image_art: {
                                ...draft.image_art,
                                auto_generate_on_turn: e.target.checked,
                              },
                            })
                          }
                          className="accent-amber-500"
                        />
                        Auto-paint asynchronously when a turn updates the scene (never blocks play)
                      </label>
                    </div>
                  )}

                  {/* SQLite Cache Stats + Clear */}
                  <div className="flex flex-wrap items-center justify-between gap-2 border-t border-obsidian-800 pt-2 text-[11px] text-parchment-400">
                    <span>
                      SQLite PNG Cache:{' '}
                      <strong className="font-mono text-parchment-200">
                        {artCacheStats?.entry_count ?? 0} images
                      </strong>{' '}
                      ({((artCacheStats?.total_bytes ?? 0) / 1024).toFixed(1)} KB)
                    </span>
                    <button
                      type="button"
                      disabled={clearingCache || (artCacheStats?.entry_count ?? 0) === 0}
                      onClick={handleClearArtCache}
                      className="inline-flex items-center gap-1 rounded border border-obsidian-700 bg-obsidian-900 px-2 py-1 text-parchment-300 hover:border-red-500/40 hover:text-red-200 disabled:opacity-40"
                    >
                      <Trash2 className="h-3 w-3" />
                      Clear PNG Cache
                    </button>
                  </div>
                </div>
                  </>
                )}

                {activeTab === 'multiplayer' && (
                  <div className="space-y-4">
                    <NatDiagnosticsBadge
                      report={natReport}
                      testing={natTesting}
                      onRunDiagnostics={async () => {
                        setNatTesting(true);
                        setError(null);
                        try {
                          const r = await api.runNatDiagnostics();
                          setNatReport(r);
                          setStatus('NAT diagnostics updated.');
                        } catch (err) {
                          setError(formatError(err));
                        } finally {
                          setNatTesting(false);
                        }
                      }}
                    />

                    <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                      <div>
                        <label className="text-parchment-400">Default Display Name</label>
                        <input
                          type="text"
                          maxLength={48}
                          value={draft.multiplayer.display_name}
                          onChange={(e) =>
                            setDraft({
                              ...draft,
                              multiplayer: {
                                ...draft.multiplayer,
                                display_name: e.target.value,
                              },
                            })
                          }
                          className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-100"
                        />
                      </div>
                      <div>
                        <label className="text-parchment-400">Default Max Party Size (2–6)</label>
                        <input
                          type="number"
                          min={2}
                          max={6}
                          value={draft.multiplayer.max_party_size}
                          onChange={(e) =>
                            setDraft({
                              ...draft,
                              multiplayer: {
                                ...draft.multiplayer,
                                max_party_size: Math.min(6, Math.max(2, Number(e.target.value) || 4)),
                              },
                            })
                          }
                          className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 font-mono text-parchment-100"
                        />
                      </div>
                    </div>

                    <div className="rounded-xl border border-obsidian-700 bg-obsidian-950/70 p-3.5 space-y-2.5">
                      <div className="font-semibold text-parchment-100">
                        P2P QUIC Transport &amp; Signaling Options
                      </div>
                      <label className="flex items-center gap-2 text-parchment-200 cursor-pointer">
                        <input
                          type="checkbox"
                          checked={draft.multiplayer.enable_lan_mdns}
                          onChange={(e) =>
                            setDraft({
                              ...draft,
                              multiplayer: {
                                ...draft.multiplayer,
                                enable_lan_mdns: e.target.checked,
                              },
                            })
                          }
                          className="accent-amber-500"
                        />
                        Enable LAN mDNS Discovery (`_forgefable._udp.local.`)
                      </label>
                      <label className="flex items-center gap-2 text-parchment-200 cursor-pointer">
                        <input
                          type="checkbox"
                          checked={draft.multiplayer.enable_nostr_signaling}
                          onChange={(e) =>
                            setDraft({
                              ...draft,
                              multiplayer: {
                                ...draft.multiplayer,
                                enable_nostr_signaling: e.target.checked,
                              },
                            })
                          }
                          className="accent-amber-500"
                        />
                        Enable Ephemeral Nostr Room Code Signaling (closed after QUIC handshake)
                      </label>
                      <label className="flex items-center gap-2 text-parchment-200 cursor-pointer">
                        <input
                          type="checkbox"
                          checked={draft.multiplayer.auto_sync_scene_art}
                          onChange={(e) =>
                            setDraft({
                              ...draft,
                              multiplayer: {
                                ...draft.multiplayer,
                                auto_sync_scene_art: e.target.checked,
                              },
                            })
                          }
                          className="accent-amber-500"
                        />
                        Auto-sync Host-generated AI Scene Art to connected Guests
                      </label>
                    </div>

                    <div className="grid grid-cols-1 gap-3 sm:grid-cols-2">
                      <div className="space-y-1.5">
                        <div className="flex items-center justify-between">
                          <label className="text-parchment-400">
                            Self-Hosted Iroh Relay URL (`https://`)
                          </label>
                          <button
                            type="button"
                            onClick={() =>
                              setDraft({
                                ...draft,
                                multiplayer: {
                                  ...draft.multiplayer,
                                  relay_url: DEFAULT_IROH_RELAY_URL,
                                },
                              })
                            }
                            className="text-[10px] text-amber-300 hover:underline"
                          >
                            Reset default
                          </button>
                        </div>
                        <input
                          type="url"
                          value={draft.multiplayer.relay_url}
                          onChange={(e) =>
                            setDraft({
                              ...draft,
                              multiplayer: {
                                ...draft.multiplayer,
                                relay_url: e.target.value,
                              },
                            })
                          }
                          placeholder={DEFAULT_IROH_RELAY_URL}
                          className="w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-2 font-mono text-[11px] text-parchment-100 focus:border-amber-500 focus:outline-none"
                        />
                        <p className="text-[10px] leading-relaxed text-parchment-400">
                          Routes all relay and QUIC Address Discovery (`7842/udp`) traffic through
                          our self-hosted relay and automatically upgrades to direct P2P when
                          possible. Leave blank for LAN-only mode, or set{' '}
                          <span className="font-mono text-parchment-300">FORGE_FABLE_RELAY_URL</span>{' '}
                          in the environment to override.
                        </p>
                      </div>

                      <div className="space-y-1">
                        <div className="flex items-center justify-between">
                          <label className="text-parchment-400">
                            Nostr Signaling Relays (`wss://`, one per line)
                          </label>
                          <button
                            type="button"
                            onClick={() => setNostrRelaysText(DEFAULT_NOSTR_RELAYS.join('\n'))}
                            className="text-[10px] text-amber-300 hover:underline"
                          >
                            Reset defaults
                          </button>
                        </div>
                        <textarea
                          rows={4}
                          value={nostrRelaysText}
                          onChange={(e) => setNostrRelaysText(e.target.value)}
                          className="w-full rounded-lg border border-obsidian-700 bg-obsidian-950 p-2 font-mono text-[11px] text-parchment-100"
                        />
                      </div>
                    </div>
                  </div>
                )}

                <button
                  type="submit"
                  disabled={saving}
                  className="inline-flex items-center gap-1.5 rounded-xl bg-amber-500 px-4 py-2 font-bold text-obsidian-950 hover:bg-amber-400 disabled:opacity-50"
                >
                  <Save className="h-4 w-4" />
                  {saving ? 'Saving...' : 'Save Settings'}
                </button>
              </form>

              {/* BYOK Image API Key Section (only shown in Audio & Art tab when BYOK OpenAI-compatible images selected) */}
              {activeTab === 'audio_art' && draft.image_art.provider_kind === 'open_ai_compatible' && (
                <div className="rounded-xl border border-obsidian-700 bg-obsidian-950/70 p-4 space-y-2.5">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <div className="flex items-center gap-1.5 font-semibold text-parchment-100">
                      <KeyRound className="h-4 w-4 text-amber-400" />
                      BYOK Image API Key (OS SecretStore)
                    </div>
                    <span
                      className={`rounded px-2 py-0.5 text-[11px] font-semibold ${
                        view.has_image_api_key
                          ? 'bg-emerald-500/20 text-emerald-300'
                          : 'bg-obsidian-800 text-parchment-400'
                      }`}
                    >
                      {view.has_image_api_key ? 'Image Key Stored' : 'No Image Key Stored'}
                    </span>
                  </div>
                  <div className="flex flex-wrap gap-2">
                    <input
                      type="password"
                      value={imageApiKeyInput}
                      onChange={(e) => setImageApiKeyInput(e.target.value)}
                      placeholder="sk-..."
                      className="min-w-[160px] flex-1 rounded-lg border border-obsidian-700 bg-obsidian-900 px-3 py-1.5 font-mono text-parchment-100"
                    />
                    <button
                      type="button"
                      disabled={savingImageKey || !imageApiKeyInput.trim()}
                      onClick={handleSaveImageKey}
                      className="rounded-lg bg-amber-500 px-3 py-1.5 font-semibold text-obsidian-950 hover:bg-amber-400 disabled:opacity-40"
                    >
                      Save Key
                    </button>
                    {view.has_image_api_key && (
                      <button
                        type="button"
                        disabled={savingImageKey}
                        onClick={handleDeleteImageKey}
                        className="inline-flex items-center gap-1 rounded-lg border border-red-500/40 bg-red-500/15 px-2.5 py-1.5 text-red-200 hover:bg-red-500/25"
                      >
                        <Trash2 className="h-3.5 w-3.5" />
                        Remove
                      </button>
                    )}
                  </div>
                </div>
              )}

              {/* SecretStore API Key Section */}
              {activeTab === 'providers' && (
              <div className="rounded-xl border border-obsidian-700 bg-obsidian-950/70 p-4 space-y-2.5">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-1.5 font-semibold text-parchment-100">
                    <KeyRound className="h-4 w-4 text-amber-400" />
                    {nativeRuntime ? 'BYOK API Key (OS SecretStore)' : 'BYOK API Key (Local Browser Storage)'}
                  </div>
                  <div className="flex items-center gap-2 text-[11px]">
                    <span className="rounded bg-obsidian-800 px-2 py-0.5 font-mono text-parchment-300">
                      {view.secret_store_backend}
                    </span>
                    <span
                      className={`rounded px-2 py-0.5 font-semibold ${
                        view.has_api_key
                          ? 'bg-emerald-500/20 text-emerald-300'
                          : 'bg-obsidian-800 text-parchment-400'
                      }`}
                    >
                      {view.has_api_key ? 'Key Stored' : 'No Key Stored'}
                    </span>
                  </div>
                </div>
                <p className="text-[11px] text-parchment-400">
                  {nativeRuntime
                    ? 'API keys are stored exclusively in the OS Keychain / Credential Manager / Android Keystore and never written to settings.json.'
                    : 'Stored locally in your browser IndexedDB for this device only and sent directly to your configured provider Base URL.'}
                </p>
                <div className="flex flex-wrap gap-2">
                  <input
                    type="password"
                    value={apiKeyInput}
                    onChange={(e) => setApiKeyInput(e.target.value)}
                    placeholder="sk-..."
                    className="min-w-[160px] flex-1 rounded-lg border border-obsidian-700 bg-obsidian-900 px-3 py-1.5 font-mono text-parchment-100"
                  />
                  <button
                    type="button"
                    disabled={savingKey || !apiKeyInput.trim()}
                    onClick={handleSaveKey}
                    className="rounded-lg bg-amber-500 px-3 py-1.5 font-semibold text-obsidian-950 hover:bg-amber-400 disabled:opacity-40"
                  >
                    Save Key
                  </button>
                  {view.has_api_key && (
                    <button
                      type="button"
                      disabled={savingKey}
                      onClick={handleDeleteKey}
                      className="inline-flex items-center gap-1 rounded-lg border border-red-500/40 bg-red-500/15 px-2.5 py-1.5 text-red-200 hover:bg-red-500/25"
                    >
                      <Trash2 className="h-3.5 w-3.5" />
                      Remove
                    </button>
                  )}
                </div>
              </div>
              )}
            </>
          )}

          {draft && view && activeTab === 'backup' && (
              <div className="rounded-xl border border-obsidian-700 bg-obsidian-950/70 p-4 space-y-3">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-1.5 font-semibold text-parchment-100">
                    <Database className="h-4 w-4 text-amber-400" />
                    Cross-Device Save Export &amp; Import (.fable.json)
                  </div>
                  {activeCampaign && (
                    <button
                      type="button"
                      onClick={handleExport}
                      className="inline-flex items-center gap-1.5 rounded-lg border border-amber-500/40 bg-amber-500/15 px-3 py-1.5 font-semibold text-amber-200 hover:bg-amber-500/25"
                    >
                      <Download className="h-3.5 w-3.5" />
                      Export "{activeCampaign.title}"
                    </button>
                  )}
                </div>

                {exportMessage && (
                  <div className="text-emerald-300 font-mono text-[11px]">{exportMessage}</div>
                )}

                <div className="border-t border-obsidian-800 pt-3 space-y-2">
                  <div className="flex flex-wrap items-center justify-between gap-2">
                    <span className="font-medium text-parchment-200">Import Campaign Bundle</span>
                    <label className="inline-flex cursor-pointer items-center gap-1 rounded-lg border border-obsidian-600 bg-obsidian-800 px-2.5 py-1 text-parchment-200 hover:border-amber-500/40">
                      <Upload className="h-3.5 w-3.5" />
                      Load .fable.json File
                      <input
                        type="file"
                        accept=".json,.fable.json"
                        onChange={handleFileUpload}
                        className="hidden"
                      />
                    </label>
                  </div>

                  <textarea
                    rows={3}
                    value={importJson}
                    onChange={(e) => setImportJson(e.target.value)}
                    placeholder="Or paste exported bundle JSON here..."
                    className="w-full rounded-lg border border-obsidian-700 bg-obsidian-900 p-2 font-mono text-[11px] text-parchment-200"
                  />

                  <div className="flex flex-wrap items-center gap-2">
                    <select
                      value={importStrategy}
                      onChange={(e) =>
                        setImportStrategy(
                          e.target.value as 'fail_if_exists' | 'clone_with_new_id',
                        )
                      }
                      className="rounded-lg border border-obsidian-700 bg-obsidian-900 px-2.5 py-1.5 text-parchment-100"
                    >
                      <option value="clone_with_new_id">Clone with new Campaign ID</option>
                      <option value="fail_if_exists">Preserve Original ID (fail if exists)</option>
                    </select>
                    {importStrategy === 'clone_with_new_id' && (
                      <input
                        type="text"
                        value={cloneId}
                        onChange={(e) => setCloneId(e.target.value)}
                        placeholder="new_campaign_id"
                        className="min-w-[140px] flex-1 rounded-lg border border-obsidian-700 bg-obsidian-900 px-2.5 py-1.5 font-mono text-parchment-100"
                      />
                    )}
                    <button
                      type="button"
                      disabled={importing || !importJson.trim()}
                      onClick={handleImport}
                      className="rounded-lg bg-amber-500 px-3.5 py-1.5 font-semibold text-obsidian-950 hover:bg-amber-400 disabled:opacity-40"
                    >
                      {importing ? 'Importing...' : 'Import Bundle'}
                    </button>
                  </div>
                </div>

                {!nativeRuntime && (
                  <div className="rounded-lg border border-obsidian-700 bg-obsidian-900/80 px-3 py-2 text-[11px] text-parchment-300 space-y-1">
                    <div className="flex items-center justify-between gap-2">
                      <span className="font-semibold text-parchment-100">
                        Browser Storage Protection
                      </span>
                      <span
                        className={`rounded px-2 py-0.5 font-mono text-[10px] ${
                          storageStatus === 'persisted' || isPwaStandalone()
                            ? 'bg-emerald-500/20 text-emerald-300'
                            : 'bg-amber-500/15 text-amber-300'
                        }`}
                      >
                        {isPwaStandalone()
                          ? 'Home Screen Protected'
                          : storageStatus === 'persisted'
                            ? 'Persistent Storage'
                            : 'Standard Browser Cache'}
                      </span>
                    </div>
                    <p className="text-parchment-400 leading-relaxed">
                      {isIosDevice() && !isPwaStandalone()
                        ? 'Tip: On iOS Safari, add Forge & Fable to your Home Screen to protect IndexedDB saves from 7-day inactivity eviction. You can also export .fable.json backups to iCloud Drive at any time.'
                        : 'Campaigns are stored locally in IndexedDB and export as schema-v1 .fable.json bundles compatible with Windows & Android Forge & Fable.'}
                    </p>
                  </div>
                )}

                <div className="border-t border-obsidian-800 pt-2 font-mono text-[10px] text-parchment-400 space-y-0.5 break-all">
                  <div>{nativeRuntime ? 'SQLite DB' : 'Local Store'}: {view.db_path}</div>
                  <div>Exports: {view.exports_dir}</div>
                  {nativeRuntime && <div>Models Dir: {view.models_dir}</div>}
                </div>
              </div>
          )}
        </div>
      </div>
    </div>
  );
}

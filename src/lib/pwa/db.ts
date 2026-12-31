import type {
  AppSettings,
  CampaignRecord,
  CharacterLegacy,
  CodexEntry,
  CustomEntity,
  GameEvent,
  ImageProviderKind,
  RollingSummary,
  SceneArtCacheStats,
  SceneArtResponse,
  WorldChronicle,
} from '../../types/ipc';

const DB_NAME = 'forge_and_fable_pwa_v1';
const DB_VERSION = 1;
const MAX_CACHED_IMAGES = 100;

export interface CachedSceneArtRecord {
  prompt_hash: string;
  prompt: string;
  negative_prompt: string;
  provider_kind: ImageProviderKind;
  model: string;
  width: number;
  height: number;
  mime_type: string;
  data_url: string;
  byte_len: number;
  created_at: number;
  last_accessed_at: number;
}

export interface CampaignBundleData {
  schema_version: number;
  exported_at_epoch_s: number;
  campaign: CampaignRecord;
  events: GameEvent[];
  rolling_summaries: RollingSummary[];
  codex_entries: CodexEntry[];
  custom_entities: CustomEntity[];
  world_chronicles: WorldChronicle[];
  character_legacies: CharacterLegacy[];
}

interface KvRow {
  key: string;
  value: unknown;
}

const STORES = {
  kv: 'kv',
  campaigns: 'campaigns',
  events: 'events',
  rollingSummaries: 'rolling_summaries',
  codex: 'codex',
  customEntities: 'custom_entities',
  worldChronicles: 'world_chronicles',
  characterLegacies: 'character_legacies',
  sceneArtCache: 'scene_art_cache',
} as const;

export function defaultPwaSettings(): AppSettings {
  return {
    provider_kind: 'open_ai_compatible',
    profile_id: 'default',
    base_url: 'https://openrouter.ai/api/v1',
    model: 'google/gemini-2.5-flash',
    timeout_secs: 120,
    temperature: 0.7,
    max_tokens: 1024,
    repair_max_tokens: 512,
    enable_json_repair: true,
    pricing: {
      input_usd_per_million: 0.15,
      output_usd_per_million: 0.6,
    },
    graphics_modular: true,
    hot_window_turns: 6,
    local_model_path: null,
    local_accelerator: 'auto',
    local_gpu_layers: null,
    image_art: {
      enabled: false,
      provider_kind: 'disabled',
      profile_id: 'default',
      base_url: 'https://api.openai.com/v1',
      model: 'gpt-image-1',
      width: 1024,
      height: 1024,
      steps: 20,
      cfg_scale: 6.5,
      timeout_secs: 90,
      negative_prompt: 'text, watermark, signature, modern UI, blurry, lowres',
      auto_generate_on_turn: false,
      local_model_path: null,
      local_taesd_path: null,
      vae_tiling: true,
      evict_llm_before_generation: true,
    },
    audio: {
      muted: false,
      master_volume: 0.7,
      ambience_volume: 0.45,
      sfx_volume: 0.8,
      dice_3d_enabled: true,
    },
    multiplayer: {
      display_name: 'Adventurer',
      max_party_size: 4,
      enable_lan_mdns: false,
      enable_nostr_signaling: false,
      nostr_relays: ['wss://relay.damus.io', 'wss://nos.lol', 'wss://relay.primal.net'],
      relay_url: 'https://ffrelay.rustedkeyboard.com/',
      auto_sync_scene_art: true,
    },
  };
}

function hasIndexedDb(): boolean {
  return typeof indexedDB !== 'undefined' && indexedDB !== null;
}

function reqToPromise<T>(request: IDBRequest<T>): Promise<T> {
  return new Promise((resolve, reject) => {
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error ?? new Error('IndexedDB request failed'));
  });
}

function txDone(tx: IDBTransaction): Promise<void> {
  return new Promise((resolve, reject) => {
    tx.oncomplete = () => resolve();
    tx.onerror = () => reject(tx.error ?? new Error('IndexedDB transaction failed'));
    tx.onabort = () => reject(tx.error ?? new Error('IndexedDB transaction aborted'));
  });
}

export class PwaDatabase {
  private dbPromise: Promise<IDBDatabase> | null = null;
  private useMemoryFallback: boolean;

  // In-memory fallback (used in Vitest/Node or restricted private browsing)
  private memKv = new Map<string, unknown>();
  private memCampaigns = new Map<string, CampaignRecord>();
  private memEvents = new Map<string, GameEvent[]>();
  private memSummaries = new Map<string, RollingSummary>();
  private memCodex = new Map<string, CodexEntry>();
  private memEntities = new Map<string, CustomEntity>();
  private memChronicles = new Map<string, WorldChronicle>();
  private memLegacies = new Map<string, CharacterLegacy>();
  private memArt = new Map<string, CachedSceneArtRecord>();

  constructor(forceMemory = false) {
    this.useMemoryFallback = forceMemory || !hasIndexedDb();
  }

  private async open(): Promise<IDBDatabase> {
    if (this.dbPromise) return this.dbPromise;
    this.dbPromise = new Promise<IDBDatabase>((resolve, reject) => {
      const req = indexedDB.open(DB_NAME, DB_VERSION);
      req.onupgradeneeded = () => {
        const db = req.result;
        if (!db.objectStoreNames.contains(STORES.kv)) {
          db.createObjectStore(STORES.kv, { keyPath: 'key' });
        }
        if (!db.objectStoreNames.contains(STORES.campaigns)) {
          db.createObjectStore(STORES.campaigns, { keyPath: 'id' });
        }
        if (!db.objectStoreNames.contains(STORES.events)) {
          const evStore = db.createObjectStore(STORES.events, {
            keyPath: ['campaign_id', 'seq'],
          });
          evStore.createIndex('by_campaign', 'campaign_id', { unique: false });
        }
        if (!db.objectStoreNames.contains(STORES.rollingSummaries)) {
          const sStore = db.createObjectStore(STORES.rollingSummaries, { keyPath: 'id' });
          sStore.createIndex('by_campaign', 'campaign_id', { unique: false });
        }
        if (!db.objectStoreNames.contains(STORES.codex)) {
          const cStore = db.createObjectStore(STORES.codex, { keyPath: 'id' });
          cStore.createIndex('by_campaign', 'campaign_id', { unique: false });
        }
        if (!db.objectStoreNames.contains(STORES.customEntities)) {
          db.createObjectStore(STORES.customEntities, { keyPath: 'id' });
        }
        if (!db.objectStoreNames.contains(STORES.worldChronicles)) {
          const chStore = db.createObjectStore(STORES.worldChronicles, { keyPath: 'id' });
          chStore.createIndex('by_campaign', 'campaign_id', { unique: false });
        }
        if (!db.objectStoreNames.contains(STORES.characterLegacies)) {
          const lStore = db.createObjectStore(STORES.characterLegacies, { keyPath: 'id' });
          lStore.createIndex('by_campaign', 'source_campaign_id', { unique: false });
        }
        if (!db.objectStoreNames.contains(STORES.sceneArtCache)) {
          const aStore = db.createObjectStore(STORES.sceneArtCache, { keyPath: 'prompt_hash' });
          aStore.createIndex('by_last_accessed', 'last_accessed_at', { unique: false });
        }
      };
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error ?? new Error('Failed to open IndexedDB'));
    }).catch((err) => {
      // Gracefully degrade to in-memory if Safari blocks IndexedDB
      console.warn('[Forge & Fable PWA] IndexedDB unavailable, falling back to memory:', err);
      this.useMemoryFallback = true;
      this.dbPromise = null;
      throw err;
    });
    return this.dbPromise;
  }

  private async withDb<T>(
    idbFn: (db: IDBDatabase) => Promise<T>,
    memFn: () => T,
  ): Promise<T> {
    if (this.useMemoryFallback) {
      return memFn();
    }
    try {
      const db = await this.open();
      return await idbFn(db);
    } catch {
      if (this.useMemoryFallback) {
        return memFn();
      }
      throw new Error('Local browser database operation failed');
    }
  }

  // ---------------- KV (Settings, API Keys, Event ID Counter) ----------------

  async getKv<T>(key: string): Promise<T | null> {
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.kv, 'readonly');
        const row = (await reqToPromise(tx.objectStore(STORES.kv).get(key))) as KvRow | undefined;
        return row ? (structuredClone(row.value) as T) : null;
      },
      () => (this.memKv.has(key) ? (structuredClone(this.memKv.get(key)) as T) : null),
    );
  }

  async setKv<T>(key: string, value: T): Promise<void> {
    const copy = structuredClone(value);
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.kv, 'readwrite');
        tx.objectStore(STORES.kv).put({ key, value: copy });
        await txDone(tx);
      },
      () => {
        this.memKv.set(key, copy);
      },
    );
  }

  async deleteKv(key: string): Promise<void> {
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.kv, 'readwrite');
        tx.objectStore(STORES.kv).delete(key);
        await txDone(tx);
      },
      () => {
        this.memKv.delete(key);
      },
    );
  }

  async nextEventId(): Promise<number> {
    const current = (await this.getKv<number>('event_id_counter')) ?? 1;
    await this.setKv('event_id_counter', current + 1);
    return current;
  }

  async getSettings(): Promise<AppSettings> {
    const saved = await this.getKv<Partial<AppSettings>>('app_settings');
    const defaults = defaultPwaSettings();
    if (!saved) return defaults;
    return {
      ...defaults,
      ...saved,
      image_art: { ...defaults.image_art, ...(saved.image_art ?? {}) },
      audio: { ...defaults.audio, ...(saved.audio ?? {}) },
      multiplayer: { ...defaults.multiplayer, ...(saved.multiplayer ?? {}) },
    };
  }

  async saveSettings(settings: AppSettings): Promise<void> {
    await this.setKv('app_settings', settings);
  }

  async getApiKey(profileId: string): Promise<string | null> {
    return this.getKv<string>(`api_key:${profileId}`);
  }

  async setApiKey(profileId: string, key: string): Promise<void> {
    await this.setKv(`api_key:${profileId}`, key);
  }

  async deleteApiKey(profileId: string): Promise<void> {
    await this.deleteKv(`api_key:${profileId}`);
  }

  async getImageApiKey(profileId: string): Promise<string | null> {
    return this.getKv<string>(`image_api_key:${profileId}`);
  }

  async setImageApiKey(profileId: string, key: string): Promise<void> {
    await this.setKv(`image_api_key:${profileId}`, key);
  }

  async deleteImageApiKey(profileId: string): Promise<void> {
    await this.deleteKv(`image_api_key:${profileId}`);
  }

  // ---------------- Campaigns & Append-Only Events ----------------

  async getCampaignRecord(campaignId: string): Promise<CampaignRecord | null> {
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.campaigns, 'readonly');
        const rec = (await reqToPromise(tx.objectStore(STORES.campaigns).get(campaignId))) as
          | CampaignRecord
          | undefined;
        return rec ? structuredClone(rec) : null;
      },
      () => {
        const found = this.memCampaigns.get(campaignId);
        return found ? structuredClone(found) : null;
      },
    );
  }

  async listCampaignRecords(): Promise<CampaignRecord[]> {
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.campaigns, 'readonly');
        const all = (await reqToPromise(tx.objectStore(STORES.campaigns).getAll())) as CampaignRecord[];
        return all.sort((a, b) => b.updated_at - a.updated_at);
      },
      () =>
        Array.from(this.memCampaigns.values())
          .map((c) => structuredClone(c))
          .sort((a, b) => b.updated_at - a.updated_at),
    );
  }

  async putCampaignRecord(record: CampaignRecord): Promise<void> {
    const copy = structuredClone(record);
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.campaigns, 'readwrite');
        tx.objectStore(STORES.campaigns).put(copy);
        await txDone(tx);
      },
      () => {
        this.memCampaigns.set(copy.id, copy);
      },
    );
  }

  async listEvents(campaignId: string): Promise<GameEvent[]> {
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.events, 'readonly');
        const idx = tx.objectStore(STORES.events).index('by_campaign');
        const all = (await reqToPromise(idx.getAll(IDBKeyRange.only(campaignId)))) as GameEvent[];
        return all.sort((a, b) => a.seq - b.seq);
      },
      () =>
        (this.memEvents.get(campaignId) ?? [])
          .map((e) => structuredClone(e))
          .sort((a, b) => a.seq - b.seq),
    );
  }

  async appendEvent(event: GameEvent, updateCampaignTurn?: { turn: number; updatedAt: number }): Promise<void> {
    const copy = structuredClone(event);
    return this.withDb(
      async (db) => {
        const tx = db.transaction([STORES.events, STORES.campaigns], 'readwrite');
        tx.objectStore(STORES.events).put(copy);
        if (updateCampaignTurn) {
          const campStore = tx.objectStore(STORES.campaigns);
          const rec = (await reqToPromise(campStore.get(copy.campaign_id))) as
            | CampaignRecord
            | undefined;
          if (rec) {
            rec.current_turn = updateCampaignTurn.turn;
            rec.updated_at = updateCampaignTurn.updatedAt;
            campStore.put(rec);
          }
        }
        await txDone(tx);
      },
      () => {
        const arr = this.memEvents.get(copy.campaign_id) ?? [];
        arr.push(copy);
        this.memEvents.set(copy.campaign_id, arr);
        if (updateCampaignTurn) {
          const rec = this.memCampaigns.get(copy.campaign_id);
          if (rec) {
            rec.current_turn = updateCampaignTurn.turn;
            rec.updated_at = updateCampaignTurn.updatedAt;
          }
        }
      },
    );
  }

  // ---------------- Rolling Summaries & Codex ----------------

  async listRollingSummaries(campaignId: string): Promise<RollingSummary[]> {
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.rollingSummaries, 'readonly');
        const idx = tx.objectStore(STORES.rollingSummaries).index('by_campaign');
        const rows = (await reqToPromise(idx.getAll(IDBKeyRange.only(campaignId)))) as RollingSummary[];
        return rows.sort((a, b) => a.from_turn - b.from_turn);
      },
      () =>
        Array.from(this.memSummaries.values())
          .filter((s) => s.campaign_id === campaignId)
          .map((s) => structuredClone(s))
          .sort((a, b) => a.from_turn - b.from_turn),
    );
  }

  async listCodexEntries(campaignId: string, category?: string | null): Promise<CodexEntry[]> {
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.codex, 'readonly');
        const idx = tx.objectStore(STORES.codex).index('by_campaign');
        const rows = (await reqToPromise(idx.getAll(IDBKeyRange.only(campaignId)))) as CodexEntry[];
        return rows
          .filter((c) => !category || c.category === category)
          .sort((a, b) => b.last_updated_turn - a.last_updated_turn || a.name.localeCompare(b.name));
      },
      () =>
        Array.from(this.memCodex.values())
          .filter((c) => c.campaign_id === campaignId && (!category || c.category === category))
          .map((c) => structuredClone(c))
          .sort((a, b) => b.last_updated_turn - a.last_updated_turn || a.name.localeCompare(b.name)),
    );
  }

  async upsertCodexEntry(entry: CodexEntry): Promise<CodexEntry> {
    const copy = structuredClone(entry);
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.codex, 'readwrite');
        tx.objectStore(STORES.codex).put(copy);
        await txDone(tx);
        return structuredClone(copy);
      },
      () => {
        this.memCodex.set(copy.id, copy);
        return structuredClone(copy);
      },
    );
  }

  // ---------------- Bestiary / Custom Entities ----------------

  async listCustomEntities(): Promise<CustomEntity[]> {
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.customEntities, 'readonly');
        const rows = (await reqToPromise(
          tx.objectStore(STORES.customEntities).getAll(),
        )) as CustomEntity[];
        return rows.sort((a, b) => b.created_at - a.created_at);
      },
      () =>
        Array.from(this.memEntities.values())
          .map((e) => structuredClone(e))
          .sort((a, b) => b.created_at - a.created_at),
    );
  }

  async upsertCustomEntity(entity: CustomEntity): Promise<CustomEntity> {
    const copy = structuredClone(entity);
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.customEntities, 'readwrite');
        tx.objectStore(STORES.customEntities).put(copy);
        await txDone(tx);
        return structuredClone(copy);
      },
      () => {
        this.memEntities.set(copy.id, copy);
        return structuredClone(copy);
      },
    );
  }

  async setCustomEntityEnabled(entityId: string, enabled: boolean): Promise<boolean> {
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.customEntities, 'readwrite');
        const store = tx.objectStore(STORES.customEntities);
        const found = (await reqToPromise(store.get(entityId))) as CustomEntity | undefined;
        if (!found) return false;
        found.enabled_for_encounters = enabled;
        store.put(found);
        await txDone(tx);
        return true;
      },
      () => {
        const found = this.memEntities.get(entityId);
        if (!found) return false;
        found.enabled_for_encounters = enabled;
        return true;
      },
    );
  }

  // ---------------- World Chronicles & Character Legacies ----------------

  async listWorldChronicles(campaignId?: string | null): Promise<WorldChronicle[]> {
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.worldChronicles, 'readonly');
        const store = tx.objectStore(STORES.worldChronicles);
        const rows = (
          campaignId
            ? await reqToPromise(store.index('by_campaign').getAll(IDBKeyRange.only(campaignId)))
            : await reqToPromise(store.getAll())
        ) as WorldChronicle[];
        return rows.sort((a, b) => b.created_at - a.created_at);
      },
      () =>
        Array.from(this.memChronicles.values())
          .filter((c) => !campaignId || c.campaign_id === campaignId)
          .map((c) => structuredClone(c))
          .sort((a, b) => b.created_at - a.created_at),
    );
  }

  async getWorldChronicle(chronicleId: string): Promise<WorldChronicle | null> {
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.worldChronicles, 'readonly');
        const found = (await reqToPromise(
          tx.objectStore(STORES.worldChronicles).get(chronicleId),
        )) as WorldChronicle | undefined;
        return found ? structuredClone(found) : null;
      },
      () => {
        const found = this.memChronicles.get(chronicleId);
        return found ? structuredClone(found) : null;
      },
    );
  }

  async putWorldChronicle(chronicle: WorldChronicle): Promise<void> {
    const copy = structuredClone(chronicle);
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.worldChronicles, 'readwrite');
        tx.objectStore(STORES.worldChronicles).put(copy);
        await txDone(tx);
      },
      () => {
        this.memChronicles.set(copy.id, copy);
      },
    );
  }

  async listCharacterLegacies(campaignId?: string | null): Promise<CharacterLegacy[]> {
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.characterLegacies, 'readonly');
        const store = tx.objectStore(STORES.characterLegacies);
        const rows = (
          campaignId
            ? await reqToPromise(store.index('by_campaign').getAll(IDBKeyRange.only(campaignId)))
            : await reqToPromise(store.getAll())
        ) as CharacterLegacy[];
        return rows.sort((a, b) => b.created_at - a.created_at);
      },
      () =>
        Array.from(this.memLegacies.values())
          .filter((l) => !campaignId || l.source_campaign_id === campaignId)
          .map((l) => structuredClone(l))
          .sort((a, b) => b.created_at - a.created_at),
    );
  }

  async putCharacterLegacy(legacy: CharacterLegacy): Promise<void> {
    const copy = structuredClone(legacy);
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.characterLegacies, 'readwrite');
        tx.objectStore(STORES.characterLegacies).put(copy);
        await txDone(tx);
      },
      () => {
        this.memLegacies.set(copy.id, copy);
      },
    );
  }

  // ---------------- Atomic Bundle Import ----------------

  async importBundleAtomic(bundle: CampaignBundleData): Promise<void> {
    const copy = structuredClone(bundle);
    return this.withDb(
      async (db) => {
        const tx = db.transaction(
          [
            STORES.campaigns,
            STORES.events,
            STORES.rollingSummaries,
            STORES.codex,
            STORES.customEntities,
            STORES.worldChronicles,
            STORES.characterLegacies,
          ],
          'readwrite',
        );
        tx.objectStore(STORES.campaigns).put(copy.campaign);
        const evStore = tx.objectStore(STORES.events);
        for (const ev of copy.events) evStore.put(ev);
        const sumStore = tx.objectStore(STORES.rollingSummaries);
        for (const s of copy.rolling_summaries) sumStore.put(s);
        const codexStore = tx.objectStore(STORES.codex);
        for (const c of copy.codex_entries) codexStore.put(c);
        const entStore = tx.objectStore(STORES.customEntities);
        for (const e of copy.custom_entities) entStore.put(e);
        const chStore = tx.objectStore(STORES.worldChronicles);
        for (const ch of copy.world_chronicles) chStore.put(ch);
        const legStore = tx.objectStore(STORES.characterLegacies);
        for (const leg of copy.character_legacies) legStore.put(leg);
        await txDone(tx);
      },
      () => {
        this.memCampaigns.set(copy.campaign.id, copy.campaign);
        this.memEvents.set(copy.campaign.id, copy.events);
        for (const s of copy.rolling_summaries) this.memSummaries.set(s.id, s);
        for (const c of copy.codex_entries) this.memCodex.set(c.id, c);
        for (const e of copy.custom_entities) this.memEntities.set(e.id, e);
        for (const ch of copy.world_chronicles) this.memChronicles.set(ch.id, ch);
        for (const leg of copy.character_legacies) this.memLegacies.set(leg.id, leg);
      },
    );
  }

  // ---------------- Scene Art LRU Cache ----------------

  async getSceneArt(promptHash: string, nowEpochS: number): Promise<SceneArtResponse | null> {
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.sceneArtCache, 'readwrite');
        const store = tx.objectStore(STORES.sceneArtCache);
        const row = (await reqToPromise(store.get(promptHash))) as CachedSceneArtRecord | undefined;
        if (!row) return null;
        row.last_accessed_at = nowEpochS;
        store.put(row);
        await txDone(tx);
        return {
          prompt_hash: row.prompt_hash,
          prompt: row.prompt,
          data_url: row.data_url,
          from_cache: true,
          provider_kind: row.provider_kind,
          width: row.width,
          height: row.height,
          byte_len: row.byte_len,
        };
      },
      () => {
        const row = this.memArt.get(promptHash);
        if (!row) return null;
        row.last_accessed_at = nowEpochS;
        return {
          prompt_hash: row.prompt_hash,
          prompt: row.prompt,
          data_url: row.data_url,
          from_cache: true,
          provider_kind: row.provider_kind,
          width: row.width,
          height: row.height,
          byte_len: row.byte_len,
        };
      },
    );
  }

  async putSceneArt(record: CachedSceneArtRecord): Promise<void> {
    const copy = structuredClone(record);
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.sceneArtCache, 'readwrite');
        const store = tx.objectStore(STORES.sceneArtCache);
        store.put(copy);
        const all = (await reqToPromise(store.getAll())) as CachedSceneArtRecord[];
        if (all.length > MAX_CACHED_IMAGES) {
          all.sort((a, b) => b.last_accessed_at - a.last_accessed_at);
          for (const stale of all.slice(MAX_CACHED_IMAGES)) {
            store.delete(stale.prompt_hash);
          }
        }
        await txDone(tx);
      },
      () => {
        this.memArt.set(copy.prompt_hash, copy);
        if (this.memArt.size > MAX_CACHED_IMAGES) {
          const sorted = Array.from(this.memArt.values()).sort(
            (a, b) => b.last_accessed_at - a.last_accessed_at,
          );
          for (const stale of sorted.slice(MAX_CACHED_IMAGES)) {
            this.memArt.delete(stale.prompt_hash);
          }
        }
      },
    );
  }

  async getSceneArtStats(): Promise<SceneArtCacheStats> {
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.sceneArtCache, 'readonly');
        const all = (await reqToPromise(
          tx.objectStore(STORES.sceneArtCache).getAll(),
        )) as CachedSceneArtRecord[];
        return {
          entry_count: all.length,
          total_bytes: all.reduce((sum, item) => sum + item.byte_len, 0),
        };
      },
      () => {
        let total = 0;
        for (const item of this.memArt.values()) total += item.byte_len;
        return { entry_count: this.memArt.size, total_bytes: total };
      },
    );
  }

  async clearSceneArt(): Promise<number> {
    return this.withDb(
      async (db) => {
        const tx = db.transaction(STORES.sceneArtCache, 'readwrite');
        const store = tx.objectStore(STORES.sceneArtCache);
        const count = await reqToPromise(store.count());
        store.clear();
        await txDone(tx);
        return count;
      },
      () => {
        const count = this.memArt.size;
        this.memArt.clear();
        return count;
      },
    );
  }
}

export const pwaDb = new PwaDatabase();

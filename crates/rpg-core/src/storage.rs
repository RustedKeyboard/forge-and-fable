use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::str::FromStr;

use crate::character::CharacterSheet;
use crate::difficulty::Difficulty;
use crate::events::{
    active_timeline, replay_campaign_events, CampaignRecord, CampaignState, GameEvent,
    GameEventPayload,
};
use crate::memory::{
    build_tiered_memory, estimate_tokens, CodexCategory, CodexEntry, RollingSummary,
    TieredMemoryView,
};
use crate::meta::{
    CharacterLegacy, CustomEntity, EncounterPoolFilter, EntityKind, LegacyOutcome, WorldChronicle,
};
use crate::persona::DmPersona;
use crate::visuals::SceneDescriptor;
use crate::CoreError;

const CURRENT_SCHEMA_VERSION: i64 = 1;

#[derive(Debug, Serialize, Deserialize)]
struct StoredEntityStats {
    ac: u8,
    max_hp: u16,
    attack_bonus: i8,
    dpr: u16,
    save_dc: u8,
}

pub struct CampaignStore {
    conn: Connection,
}

impl CampaignStore {
    /// Opens (or creates) a bundled SQLite database at an explicit filesystem path
    /// (such as Tauri's `app_data_dir()`), creating parent directories as needed.
    pub fn open(path: impl AsRef<Path>) -> Result<Self, CoreError> {
        let path_ref = path.as_ref();
        if let Some(parent) = path_ref.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .map_err(|e| CoreError::DatabaseError(format!("failed to create db dir: {e}")))?;
            }
        }
        let conn = Connection::open(path_ref).map_err(map_sql_err)?;
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA journal_mode = WAL;
             PRAGMA busy_timeout = 5000;",
        )
        .map_err(map_sql_err)?;

        let mut store = Self { conn };
        store.init_schema()?;
        Ok(store)
    }

    /// Opens an isolated in-memory SQLite database (ideal for unit tests).
    pub fn open_in_memory() -> Result<Self, CoreError> {
        let conn = Connection::open_in_memory().map_err(map_sql_err)?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .map_err(map_sql_err)?;
        let mut store = Self { conn };
        store.init_schema()?;
        Ok(store)
    }

    pub fn schema_version(&self) -> Result<i64, CoreError> {
        self.conn
            .query_row(
                "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
                [],
                |row| row.get(0),
            )
            .map_err(map_sql_err)
    }

    fn init_schema(&mut self) -> Result<(), CoreError> {
        let tx = self.conn.transaction().map_err(map_sql_err)?;
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS schema_migrations (
                version INTEGER PRIMARY KEY,
                applied_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS campaigns (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                difficulty TEXT NOT NULL,
                persona_json TEXT NOT NULL,
                rng_seed INTEGER NOT NULL,
                current_turn INTEGER NOT NULL DEFAULT 0,
                archived INTEGER NOT NULL DEFAULT 0,
                created_at INTEGER NOT NULL,
                updated_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS game_events (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                campaign_id TEXT NOT NULL,
                seq INTEGER NOT NULL,
                turn_index INTEGER NOT NULL,
                timestamp_epoch_s INTEGER NOT NULL,
                event_type TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                narrative_text TEXT,
                UNIQUE(campaign_id, seq),
                FOREIGN KEY(campaign_id) REFERENCES campaigns(id) ON DELETE CASCADE
            );

            CREATE INDEX IF NOT EXISTS idx_game_events_campaign_seq
                ON game_events(campaign_id, seq);

            CREATE TRIGGER IF NOT EXISTS trg_game_events_append_only_update
            BEFORE UPDATE ON game_events
            BEGIN
                SELECT RAISE(ABORT, 'game_events is strictly append-only');
            END;

            CREATE TABLE IF NOT EXISTS memory_summaries (
                id TEXT PRIMARY KEY,
                campaign_id TEXT NOT NULL,
                from_turn INTEGER NOT NULL,
                to_turn INTEGER NOT NULL,
                summary_text TEXT NOT NULL,
                token_estimate INTEGER NOT NULL,
                created_at INTEGER NOT NULL,
                FOREIGN KEY(campaign_id) REFERENCES campaigns(id) ON DELETE CASCADE
            );

            CREATE INDEX IF NOT EXISTS idx_memory_summaries_campaign
                ON memory_summaries(campaign_id, from_turn, to_turn);

            CREATE TABLE IF NOT EXISTS codex_entries (
                id TEXT PRIMARY KEY,
                campaign_id TEXT NOT NULL,
                category TEXT NOT NULL,
                name TEXT NOT NULL,
                summary TEXT NOT NULL,
                tags_json TEXT NOT NULL,
                status TEXT NOT NULL,
                first_seen_turn INTEGER NOT NULL,
                last_updated_turn INTEGER NOT NULL,
                metadata_json TEXT NOT NULL,
                FOREIGN KEY(campaign_id) REFERENCES campaigns(id) ON DELETE CASCADE
            );

            CREATE INDEX IF NOT EXISTS idx_codex_entries_campaign_category
                ON codex_entries(campaign_id, category);

            CREATE TABLE IF NOT EXISTS custom_entities (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                kind TEXT NOT NULL,
                cr_json TEXT NOT NULL,
                stats_json TEXT NOT NULL,
                traits_json TEXT NOT NULL,
                lore TEXT NOT NULL,
                biomes_json TEXT NOT NULL,
                tags_json TEXT NOT NULL,
                visual_hint TEXT,
                enabled_for_encounters INTEGER NOT NULL DEFAULT 1,
                source_campaign_id TEXT,
                created_at INTEGER NOT NULL
            );

            CREATE TABLE IF NOT EXISTS world_chronicle (
                id TEXT PRIMARY KEY,
                campaign_id TEXT NOT NULL,
                campaign_title TEXT NOT NULL,
                difficulty TEXT NOT NULL,
                total_turns INTEGER NOT NULL,
                epilogue_markdown TEXT NOT NULL,
                continuity_seed_json TEXT NOT NULL,
                created_at INTEGER NOT NULL,
                FOREIGN KEY(campaign_id) REFERENCES campaigns(id) ON DELETE CASCADE
            );

            CREATE TABLE IF NOT EXISTS character_legacy (
                id TEXT PRIMARY KEY,
                source_campaign_id TEXT,
                character_name TEXT NOT NULL,
                species_json TEXT NOT NULL,
                class_json TEXT NOT NULL,
                subclass_json TEXT,
                final_level INTEGER NOT NULL,
                outcome TEXT NOT NULL,
                deeds_summary TEXT NOT NULL,
                signature_items_json TEXT NOT NULL,
                sheet_snapshot_json TEXT NOT NULL,
                created_at INTEGER NOT NULL
            );",
        )
        .map_err(map_sql_err)?;

        tx.execute(
            "INSERT OR IGNORE INTO schema_migrations (version, applied_at) VALUES (?1, 0)",
            params![CURRENT_SCHEMA_VERSION],
        )
        .map_err(map_sql_err)?;

        tx.commit().map_err(map_sql_err)?;
        Ok(())
    }

    /// Creates a new campaign row and appends the initial `CampaignCreated` event (seq 1, turn 0).
    #[allow(clippy::too_many_arguments)]
    pub fn create_campaign(
        &mut self,
        campaign_id: impl Into<String>,
        title: impl Into<String>,
        difficulty: Difficulty,
        persona: DmPersona,
        rng_seed: u64,
        initial_party: Vec<CharacterSheet>,
        initial_scene: SceneDescriptor,
        created_at: i64,
    ) -> Result<CampaignState, CoreError> {
        if initial_party.is_empty() {
            return Err(CoreError::EmptyParty);
        }
        persona.validate()?;

        let campaign_id = campaign_id.into();
        let title = title.into();

        if self.campaign_exists(&campaign_id)? {
            return Err(CoreError::CampaignAlreadyExists(campaign_id));
        }

        let difficulty_json = to_json(&difficulty)?;
        let persona_json = to_json(&persona)?;
        let payload = GameEventPayload::CampaignCreated {
            title: title.clone(),
            difficulty,
            persona: persona.clone(),
            rng_seed,
            initial_party,
            initial_scene,
        };
        let payload_json = to_json(&payload)?;

        let tx = self.conn.transaction().map_err(map_sql_err)?;
        tx.execute(
            "INSERT INTO campaigns
             (id, title, difficulty, persona_json, rng_seed, current_turn, archived, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, 0, 0, ?6, ?6)",
            params![
                &campaign_id,
                &title,
                &difficulty_json,
                &persona_json,
                rng_seed as i64,
                created_at
            ],
        )
        .map_err(map_sql_err)?;

        tx.execute(
            "INSERT INTO game_events
             (campaign_id, seq, turn_index, timestamp_epoch_s, event_type, payload_json, narrative_text)
             VALUES (?1, 1, 0, ?2, ?3, ?4, NULL)",
            params![
                &campaign_id,
                created_at,
                payload.event_type_name(),
                &payload_json
            ],
        )
        .map_err(map_sql_err)?;

        tx.commit().map_err(map_sql_err)?;
        self.load_campaign_state(&campaign_id)
    }

    pub fn campaign_exists(&self, campaign_id: &str) -> Result<bool, CoreError> {
        let exists: Option<i64> = self
            .conn
            .query_row(
                "SELECT 1 FROM campaigns WHERE id = ?1",
                params![campaign_id],
                |row| row.get(0),
            )
            .optional()
            .map_err(map_sql_err)?;
        Ok(exists.is_some())
    }

    pub fn get_campaign_record(&self, campaign_id: &str) -> Result<CampaignRecord, CoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT id, title, difficulty, persona_json, rng_seed, current_turn, archived, created_at, updated_at
                 FROM campaigns WHERE id = ?1",
                params![campaign_id],
                |row| {
                    Ok((
                        row.get::<_, String>(0)?,
                        row.get::<_, String>(1)?,
                        row.get::<_, String>(2)?,
                        row.get::<_, String>(3)?,
                        row.get::<_, i64>(4)?,
                        row.get::<_, i64>(5)?,
                        row.get::<_, i64>(6)?,
                        row.get::<_, i64>(7)?,
                        row.get::<_, i64>(8)?,
                    ))
                },
            )
            .optional()
            .map_err(map_sql_err)?
            .ok_or_else(|| CoreError::CampaignNotFound(campaign_id.to_string()))?;

        Ok(CampaignRecord {
            id: row.0,
            title: row.1,
            difficulty: from_json(&row.2)?,
            persona: from_json(&row.3)?,
            rng_seed: row.4 as u64,
            current_turn: row.5.max(0) as u64,
            archived: row.6 != 0,
            created_at: row.7,
            updated_at: row.8,
        })
    }

    pub fn list_campaigns(&self) -> Result<Vec<CampaignRecord>, CoreError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, title, difficulty, persona_json, rng_seed, current_turn, archived, created_at, updated_at
                 FROM campaigns ORDER BY updated_at DESC, id ASC",
            )
            .map_err(map_sql_err)?;

        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, i64>(5)?,
                    row.get::<_, i64>(6)?,
                    row.get::<_, i64>(7)?,
                    row.get::<_, i64>(8)?,
                ))
            })
            .map_err(map_sql_err)?;

        let mut out = Vec::new();
        for item in rows {
            let r = item.map_err(map_sql_err)?;
            out.push(CampaignRecord {
                id: r.0,
                title: r.1,
                difficulty: from_json(&r.2)?,
                persona: from_json(&r.3)?,
                rng_seed: r.4 as u64,
                current_turn: r.5.max(0) as u64,
                archived: r.6 != 0,
                created_at: r.7,
                updated_at: r.8,
            });
        }
        Ok(out)
    }

    /// Appends an immutable event to `game_events` and advances `campaigns.current_turn` when higher.
    pub fn append_event(
        &mut self,
        campaign_id: &str,
        turn_index: u64,
        timestamp_epoch_s: i64,
        payload: GameEventPayload,
        narrative_text: Option<String>,
    ) -> Result<GameEvent, CoreError> {
        if !self.campaign_exists(campaign_id)? {
            return Err(CoreError::CampaignNotFound(campaign_id.to_string()));
        }

        let event_type = payload.event_type_name().to_string();
        let payload_json = to_json(&payload)?;

        let tx = self.conn.transaction().map_err(map_sql_err)?;
        let next_seq: i64 = tx
            .query_row(
                "SELECT COALESCE(MAX(seq), 0) + 1 FROM game_events WHERE campaign_id = ?1",
                params![campaign_id],
                |row| row.get(0),
            )
            .map_err(map_sql_err)?;

        tx.execute(
            "INSERT INTO game_events
             (campaign_id, seq, turn_index, timestamp_epoch_s, event_type, payload_json, narrative_text)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![
                campaign_id,
                next_seq,
                turn_index as i64,
                timestamp_epoch_s,
                &event_type,
                &payload_json,
                narrative_text.as_deref(),
            ],
        )
        .map_err(map_sql_err)?;
        let row_id = tx.last_insert_rowid();

        let new_turn = match &payload {
            GameEventPayload::TurnRewound {
                restored_turn_index,
                ..
            } => *restored_turn_index as i64,
            _ => turn_index as i64,
        };

        tx.execute(
            "UPDATE campaigns
             SET current_turn = CASE
                     WHEN ?1 = 'turn_rewound' THEN ?2
                     WHEN ?2 > current_turn THEN ?2
                     ELSE current_turn
                 END,
                 updated_at = ?3
             WHERE id = ?4",
            params![&event_type, new_turn, timestamp_epoch_s, campaign_id],
        )
        .map_err(map_sql_err)?;

        tx.commit().map_err(map_sql_err)?;

        Ok(GameEvent {
            id: row_id,
            campaign_id: campaign_id.to_string(),
            seq: next_seq as u64,
            turn_index,
            timestamp_epoch_s,
            event_type,
            payload,
            narrative_text,
        })
    }

    pub fn list_events(&self, campaign_id: &str) -> Result<Vec<GameEvent>, CoreError> {
        if !self.campaign_exists(campaign_id)? {
            return Err(CoreError::CampaignNotFound(campaign_id.to_string()));
        }

        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, campaign_id, seq, turn_index, timestamp_epoch_s, event_type, payload_json, narrative_text
                 FROM game_events
                 WHERE campaign_id = ?1
                 ORDER BY seq ASC",
            )
            .map_err(map_sql_err)?;

        let rows = stmt
            .query_map(params![campaign_id], |row| {
                Ok((
                    row.get::<_, i64>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, i64>(2)?,
                    row.get::<_, i64>(3)?,
                    row.get::<_, i64>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, Option<String>>(7)?,
                ))
            })
            .map_err(map_sql_err)?;

        let mut out = Vec::new();
        for item in rows {
            let r = item.map_err(map_sql_err)?;
            out.push(GameEvent {
                id: r.0,
                campaign_id: r.1,
                seq: r.2.max(0) as u64,
                turn_index: r.3.max(0) as u64,
                timestamp_epoch_s: r.4,
                event_type: r.5,
                payload: from_json(&r.6)?,
                narrative_text: r.7,
            });
        }
        Ok(out)
    }

    /// Replays the campaign's append-only event log into its deterministic `CampaignState`.
    pub fn load_campaign_state(&self, campaign_id: &str) -> Result<CampaignState, CoreError> {
        let events = self.list_events(campaign_id)?;
        replay_campaign_events(&events)
    }

    /// Rewinds the latest active turn by appending a `TurnRewound` marker (never deleting rows).
    /// Permanently blocked on `Difficulty::Ironman`.
    pub fn rewind_last_turn(
        &mut self,
        campaign_id: &str,
        timestamp_epoch_s: i64,
    ) -> Result<CampaignState, CoreError> {
        let record = self.get_campaign_record(campaign_id)?;
        record.difficulty.ensure_rewind_allowed()?;

        let events = self.list_events(campaign_id)?;
        let timeline = active_timeline(&events)?;
        let latest_turn = timeline.last().map(|e| e.turn_index).unwrap_or(0);
        if latest_turn == 0 {
            return Err(CoreError::NothingToRewind);
        }

        let restore_target = timeline
            .iter()
            .rev()
            .find(|e| e.turn_index < latest_turn)
            .ok_or(CoreError::NothingToRewind)?;

        let restored_to_seq = restore_target.seq;
        let restored_turn_index = restore_target.turn_index;

        self.append_event(
            campaign_id,
            restored_turn_index,
            timestamp_epoch_s,
            GameEventPayload::TurnRewound {
                reverted_turn_index: latest_turn,
                restored_to_seq,
                restored_turn_index,
            },
            None,
        )?;

        self.load_campaign_state(campaign_id)
    }

    // ---- Tiered Memory & Codex ----

    pub fn save_rolling_summary(&mut self, summary: &RollingSummary) -> Result<(), CoreError> {
        if !self.campaign_exists(&summary.campaign_id)? {
            return Err(CoreError::CampaignNotFound(summary.campaign_id.clone()));
        }
        let token_est = if summary.token_estimate > 0 {
            summary.token_estimate
        } else {
            estimate_tokens(&summary.summary_text)
        };
        self.conn
            .execute(
                "INSERT INTO memory_summaries
                 (id, campaign_id, from_turn, to_turn, summary_text, token_estimate, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
                 ON CONFLICT(id) DO UPDATE SET
                    from_turn = excluded.from_turn,
                    to_turn = excluded.to_turn,
                    summary_text = excluded.summary_text,
                    token_estimate = excluded.token_estimate",
                params![
                    &summary.id,
                    &summary.campaign_id,
                    summary.from_turn as i64,
                    summary.to_turn as i64,
                    &summary.summary_text,
                    token_est as i64,
                    summary.created_at,
                ],
            )
            .map_err(map_sql_err)?;
        Ok(())
    }

    pub fn list_rolling_summaries(
        &self,
        campaign_id: &str,
    ) -> Result<Vec<RollingSummary>, CoreError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, campaign_id, from_turn, to_turn, summary_text, token_estimate, created_at
                 FROM memory_summaries
                 WHERE campaign_id = ?1
                 ORDER BY from_turn ASC, to_turn ASC",
            )
            .map_err(map_sql_err)?;

        let rows = stmt
            .query_map(params![campaign_id], |row| {
                Ok(RollingSummary {
                    id: row.get(0)?,
                    campaign_id: row.get(1)?,
                    from_turn: row.get::<_, i64>(2)?.max(0) as u64,
                    to_turn: row.get::<_, i64>(3)?.max(0) as u64,
                    summary_text: row.get(4)?,
                    token_estimate: row.get::<_, i64>(5)?.max(0) as usize,
                    created_at: row.get(6)?,
                })
            })
            .map_err(map_sql_err)?;

        let mut out = Vec::new();
        for item in rows {
            out.push(item.map_err(map_sql_err)?);
        }
        Ok(out)
    }

    pub fn upsert_codex_entry(&mut self, entry: &CodexEntry) -> Result<(), CoreError> {
        if !self.campaign_exists(&entry.campaign_id)? {
            return Err(CoreError::CampaignNotFound(entry.campaign_id.clone()));
        }
        let tags_json = to_json(&entry.tags)?;
        let metadata_json = to_json(&entry.metadata)?;
        self.conn
            .execute(
                "INSERT INTO codex_entries
                 (id, campaign_id, category, name, summary, tags_json, status, first_seen_turn, last_updated_turn, metadata_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                 ON CONFLICT(id) DO UPDATE SET
                    category = excluded.category,
                    name = excluded.name,
                    summary = excluded.summary,
                    tags_json = excluded.tags_json,
                    status = excluded.status,
                    last_updated_turn = excluded.last_updated_turn,
                    metadata_json = excluded.metadata_json",
                params![
                    &entry.id,
                    &entry.campaign_id,
                    entry.category.as_str(),
                    &entry.name,
                    &entry.summary,
                    &tags_json,
                    &entry.status,
                    entry.first_seen_turn as i64,
                    entry.last_updated_turn as i64,
                    &metadata_json,
                ],
            )
            .map_err(map_sql_err)?;
        Ok(())
    }

    pub fn list_codex_entries(
        &self,
        campaign_id: &str,
        category_filter: Option<CodexCategory>,
    ) -> Result<Vec<CodexEntry>, CoreError> {
        let mut out = Vec::new();
        if let Some(cat) = category_filter {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, campaign_id, category, name, summary, tags_json, status, first_seen_turn, last_updated_turn, metadata_json
                     FROM codex_entries
                     WHERE campaign_id = ?1 AND category = ?2
                     ORDER BY last_updated_turn DESC, name ASC",
                )
                .map_err(map_sql_err)?;
            let rows = stmt
                .query_map(params![campaign_id, cat.as_str()], map_codex_row)
                .map_err(map_sql_err)?;
            for item in rows {
                out.push(decode_codex_row(item.map_err(map_sql_err)?)?);
            }
        } else {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, campaign_id, category, name, summary, tags_json, status, first_seen_turn, last_updated_turn, metadata_json
                     FROM codex_entries
                     WHERE campaign_id = ?1
                     ORDER BY last_updated_turn DESC, name ASC",
                )
                .map_err(map_sql_err)?;
            let rows = stmt
                .query_map(params![campaign_id], map_codex_row)
                .map_err(map_sql_err)?;
            for item in rows {
                out.push(decode_codex_row(item.map_err(map_sql_err)?)?);
            }
        }
        Ok(out)
    }

    pub fn load_tiered_memory(
        &self,
        campaign_id: &str,
        hot_window_turns: u64,
        keyword_hints: &[&str],
    ) -> Result<TieredMemoryView, CoreError> {
        let events = self.list_events(campaign_id)?;
        let summaries = self.list_rolling_summaries(campaign_id)?;
        let codex = self.list_codex_entries(campaign_id, None)?;
        build_tiered_memory(&events, &summaries, &codex, hot_window_turns, keyword_hints)
    }

    // ---- Custom Entities Encounter Pool ----

    /// Upserts a custom entity, always enforcing SRD CR stat clamping before writing.
    pub fn upsert_custom_entity(
        &mut self,
        entity: &CustomEntity,
    ) -> Result<CustomEntity, CoreError> {
        let mut clamped = entity.clone();
        clamped.clamp_in_place();

        let cr_json = to_json(&clamped.cr)?;
        let stats_json = to_json(&StoredEntityStats {
            ac: clamped.ac,
            max_hp: clamped.max_hp,
            attack_bonus: clamped.attack_bonus,
            dpr: clamped.dpr,
            save_dc: clamped.save_dc,
        })?;
        let traits_json = to_json(&clamped.traits)?;
        let biomes_json = to_json(&clamped.biomes)?;
        let tags_json = to_json(&clamped.tags)?;

        self.conn
            .execute(
                "INSERT INTO custom_entities
                 (id, name, kind, cr_json, stats_json, traits_json, lore, biomes_json, tags_json, visual_hint, enabled_for_encounters, source_campaign_id, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)
                 ON CONFLICT(id) DO UPDATE SET
                    name = excluded.name,
                    kind = excluded.kind,
                    cr_json = excluded.cr_json,
                    stats_json = excluded.stats_json,
                    traits_json = excluded.traits_json,
                    lore = excluded.lore,
                    biomes_json = excluded.biomes_json,
                    tags_json = excluded.tags_json,
                    visual_hint = excluded.visual_hint,
                    enabled_for_encounters = excluded.enabled_for_encounters,
                    source_campaign_id = excluded.source_campaign_id",
                params![
                    &clamped.id,
                    &clamped.name,
                    clamped.kind.as_str(),
                    &cr_json,
                    &stats_json,
                    &traits_json,
                    &clamped.lore,
                    &biomes_json,
                    &tags_json,
                    clamped.visual_hint.as_deref(),
                    i64::from(clamped.enabled_for_encounters),
                    clamped.source_campaign_id.as_deref(),
                    clamped.created_at,
                ],
            )
            .map_err(map_sql_err)?;

        Ok(clamped)
    }

    pub fn set_custom_entity_enabled(
        &mut self,
        entity_id: &str,
        enabled: bool,
    ) -> Result<bool, CoreError> {
        let changed = self
            .conn
            .execute(
                "UPDATE custom_entities SET enabled_for_encounters = ?1 WHERE id = ?2",
                params![i64::from(enabled), entity_id],
            )
            .map_err(map_sql_err)?;
        Ok(changed > 0)
    }

    pub fn list_custom_entities(
        &self,
        filter: &EncounterPoolFilter,
    ) -> Result<Vec<CustomEntity>, CoreError> {
        let mut stmt = self
            .conn
            .prepare(
                "SELECT id, name, kind, cr_json, stats_json, traits_json, lore, biomes_json, tags_json, visual_hint, enabled_for_encounters, source_campaign_id, created_at
                 FROM custom_entities
                 ORDER BY created_at DESC, name ASC",
            )
            .map_err(map_sql_err)?;

        let rows = stmt
            .query_map([], |row| {
                Ok((
                    row.get::<_, String>(0)?,
                    row.get::<_, String>(1)?,
                    row.get::<_, String>(2)?,
                    row.get::<_, String>(3)?,
                    row.get::<_, String>(4)?,
                    row.get::<_, String>(5)?,
                    row.get::<_, String>(6)?,
                    row.get::<_, String>(7)?,
                    row.get::<_, String>(8)?,
                    row.get::<_, Option<String>>(9)?,
                    row.get::<_, i64>(10)?,
                    row.get::<_, Option<String>>(11)?,
                    row.get::<_, i64>(12)?,
                ))
            })
            .map_err(map_sql_err)?;

        let mut out = Vec::new();
        for item in rows {
            let r = item.map_err(map_sql_err)?;
            let stats: StoredEntityStats = from_json(&r.4)?;
            let entity = CustomEntity {
                id: r.0,
                name: r.1,
                kind: EntityKind::from_str(&r.2)?,
                cr: from_json(&r.3)?,
                ac: stats.ac,
                max_hp: stats.max_hp,
                attack_bonus: stats.attack_bonus,
                dpr: stats.dpr,
                save_dc: stats.save_dc,
                traits: from_json(&r.5)?,
                lore: r.6,
                biomes: from_json(&r.7)?,
                tags: from_json(&r.8)?,
                visual_hint: r.9,
                enabled_for_encounters: r.10 != 0,
                source_campaign_id: r.11,
                created_at: r.12,
            };
            if filter.matches(&entity) {
                out.push(entity);
            }
        }
        Ok(out)
    }

    pub fn list_custom_entities_for_campaign(
        &self,
        campaign_id: &str,
    ) -> Result<Vec<CustomEntity>, CoreError> {
        let all = self.list_custom_entities(&EncounterPoolFilter::default())?;
        Ok(all
            .into_iter()
            .filter(|e| e.source_campaign_id.as_deref() == Some(campaign_id))
            .collect())
    }

    // ---- World Chronicle & Character Legacy ----

    pub fn save_world_chronicle(&mut self, chronicle: &WorldChronicle) -> Result<(), CoreError> {
        if !self.campaign_exists(&chronicle.campaign_id)? {
            return Err(CoreError::CampaignNotFound(chronicle.campaign_id.clone()));
        }
        let difficulty_json = to_json(&chronicle.difficulty)?;
        let seed_json = to_json(&chronicle.continuity_seed_json)?;
        self.conn
            .execute(
                "INSERT INTO world_chronicle
                 (id, campaign_id, campaign_title, difficulty, total_turns, epilogue_markdown, continuity_seed_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)
                 ON CONFLICT(id) DO UPDATE SET
                    campaign_title = excluded.campaign_title,
                    total_turns = excluded.total_turns,
                    epilogue_markdown = excluded.epilogue_markdown,
                    continuity_seed_json = excluded.continuity_seed_json",
                params![
                    &chronicle.id,
                    &chronicle.campaign_id,
                    &chronicle.campaign_title,
                    &difficulty_json,
                    chronicle.total_turns as i64,
                    &chronicle.epilogue_markdown,
                    &seed_json,
                    chronicle.created_at,
                ],
            )
            .map_err(map_sql_err)?;
        Ok(())
    }

    pub fn list_world_chronicles(
        &self,
        campaign_id_filter: Option<&str>,
    ) -> Result<Vec<WorldChronicle>, CoreError> {
        let mut out = Vec::new();
        if let Some(cid) = campaign_id_filter {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, campaign_id, campaign_title, difficulty, total_turns, epilogue_markdown, continuity_seed_json, created_at
                     FROM world_chronicle WHERE campaign_id = ?1 ORDER BY created_at DESC, id ASC",
                )
                .map_err(map_sql_err)?;
            let rows = stmt
                .query_map(params![cid], map_chronicle_row)
                .map_err(map_sql_err)?;
            for item in rows {
                out.push(decode_chronicle_row(item.map_err(map_sql_err)?)?);
            }
        } else {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, campaign_id, campaign_title, difficulty, total_turns, epilogue_markdown, continuity_seed_json, created_at
                     FROM world_chronicle ORDER BY created_at DESC, id ASC",
                )
                .map_err(map_sql_err)?;
            let rows = stmt
                .query_map([], map_chronicle_row)
                .map_err(map_sql_err)?;
            for item in rows {
                out.push(decode_chronicle_row(item.map_err(map_sql_err)?)?);
            }
        }
        Ok(out)
    }

    pub fn save_character_legacy(&mut self, legacy: &CharacterLegacy) -> Result<(), CoreError> {
        let species_json = to_json(&legacy.species)?;
        let class_json = to_json(&legacy.class)?;
        let subclass_json = legacy.subclass.map(|s| to_json(&s)).transpose()?;
        let sig_items_json = to_json(&legacy.signature_items)?;
        let sheet_json = to_json(&legacy.sheet_snapshot)?;

        self.conn
            .execute(
                "INSERT INTO character_legacy
                 (id, source_campaign_id, character_name, species_json, class_json, subclass_json, final_level, outcome, deeds_summary, signature_items_json, sheet_snapshot_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
                 ON CONFLICT(id) DO UPDATE SET
                    character_name = excluded.character_name,
                    final_level = excluded.final_level,
                    outcome = excluded.outcome,
                    deeds_summary = excluded.deeds_summary,
                    signature_items_json = excluded.signature_items_json,
                    sheet_snapshot_json = excluded.sheet_snapshot_json",
                params![
                    &legacy.id,
                    legacy.source_campaign_id.as_deref(),
                    &legacy.character_name,
                    &species_json,
                    &class_json,
                    subclass_json.as_deref(),
                    i64::from(legacy.final_level),
                    legacy.outcome.as_str(),
                    &legacy.deeds_summary,
                    &sig_items_json,
                    &sheet_json,
                    legacy.created_at,
                ],
            )
            .map_err(map_sql_err)?;
        Ok(())
    }

    pub fn list_character_legacies(
        &self,
        campaign_id_filter: Option<&str>,
    ) -> Result<Vec<CharacterLegacy>, CoreError> {
        let mut out = Vec::new();
        if let Some(cid) = campaign_id_filter {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, source_campaign_id, character_name, species_json, class_json, subclass_json, final_level, outcome, deeds_summary, signature_items_json, sheet_snapshot_json, created_at
                     FROM character_legacy WHERE source_campaign_id = ?1 ORDER BY created_at DESC, id ASC",
                )
                .map_err(map_sql_err)?;
            let rows = stmt
                .query_map(params![cid], map_legacy_row)
                .map_err(map_sql_err)?;
            for item in rows {
                out.push(decode_legacy_row(item.map_err(map_sql_err)?)?);
            }
        } else {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT id, source_campaign_id, character_name, species_json, class_json, subclass_json, final_level, outcome, deeds_summary, signature_items_json, sheet_snapshot_json, created_at
                     FROM character_legacy ORDER BY created_at DESC, id ASC",
                )
                .map_err(map_sql_err)?;
            let rows = stmt
                .query_map([], map_legacy_row)
                .map_err(map_sql_err)?;
            for item in rows {
                out.push(decode_legacy_row(item.map_err(map_sql_err)?)?);
            }
        }
        Ok(out)
    }

    /// Transactional bulk import helper used by `bundle::import_campaign_bundle`.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn import_bundle_atomic(
        &mut self,
        campaign: &CampaignRecord,
        events: &[GameEvent],
        summaries: &[RollingSummary],
        codex: &[CodexEntry],
        custom_entities: &[CustomEntity],
        chronicles: &[WorldChronicle],
        legacies: &[CharacterLegacy],
    ) -> Result<(), CoreError> {
        let difficulty_json = to_json(&campaign.difficulty)?;
        let persona_json = to_json(&campaign.persona)?;

        let tx = self.conn.transaction().map_err(map_sql_err)?;

        tx.execute(
            "INSERT INTO campaigns
             (id, title, difficulty, persona_json, rng_seed, current_turn, archived, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                &campaign.id,
                &campaign.title,
                &difficulty_json,
                &persona_json,
                campaign.rng_seed as i64,
                campaign.current_turn as i64,
                i64::from(campaign.archived),
                campaign.created_at,
                campaign.updated_at,
            ],
        )
        .map_err(map_sql_err)?;

        for ev in events {
            let payload_json = to_json(&ev.payload)?;
            tx.execute(
                "INSERT INTO game_events
                 (campaign_id, seq, turn_index, timestamp_epoch_s, event_type, payload_json, narrative_text)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    &campaign.id,
                    ev.seq as i64,
                    ev.turn_index as i64,
                    ev.timestamp_epoch_s,
                    &ev.event_type,
                    &payload_json,
                    ev.narrative_text.as_deref(),
                ],
            )
            .map_err(map_sql_err)?;
        }

        for s in summaries {
            let token_est = if s.token_estimate > 0 {
                s.token_estimate
            } else {
                estimate_tokens(&s.summary_text)
            };
            tx.execute(
                "INSERT INTO memory_summaries
                 (id, campaign_id, from_turn, to_turn, summary_text, token_estimate, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
                params![
                    &s.id,
                    &campaign.id,
                    s.from_turn as i64,
                    s.to_turn as i64,
                    &s.summary_text,
                    token_est as i64,
                    s.created_at,
                ],
            )
            .map_err(map_sql_err)?;
        }

        for c in codex {
            let tags_json = to_json(&c.tags)?;
            let metadata_json = to_json(&c.metadata)?;
            tx.execute(
                "INSERT INTO codex_entries
                 (id, campaign_id, category, name, summary, tags_json, status, first_seen_turn, last_updated_turn, metadata_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
                params![
                    &c.id,
                    &campaign.id,
                    c.category.as_str(),
                    &c.name,
                    &c.summary,
                    &tags_json,
                    &c.status,
                    c.first_seen_turn as i64,
                    c.last_updated_turn as i64,
                    &metadata_json,
                ],
            )
            .map_err(map_sql_err)?;
        }

        for entity in custom_entities {
            let cr_json = to_json(&entity.cr)?;
            let stats_json = to_json(&StoredEntityStats {
                ac: entity.ac,
                max_hp: entity.max_hp,
                attack_bonus: entity.attack_bonus,
                dpr: entity.dpr,
                save_dc: entity.save_dc,
            })?;
            let traits_json = to_json(&entity.traits)?;
            let biomes_json = to_json(&entity.biomes)?;
            let tags_json = to_json(&entity.tags)?;
            tx.execute(
                "INSERT OR REPLACE INTO custom_entities
                 (id, name, kind, cr_json, stats_json, traits_json, lore, biomes_json, tags_json, visual_hint, enabled_for_encounters, source_campaign_id, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    &entity.id,
                    &entity.name,
                    entity.kind.as_str(),
                    &cr_json,
                    &stats_json,
                    &traits_json,
                    &entity.lore,
                    &biomes_json,
                    &tags_json,
                    entity.visual_hint.as_deref(),
                    i64::from(entity.enabled_for_encounters),
                    entity.source_campaign_id.as_deref(),
                    entity.created_at,
                ],
            )
            .map_err(map_sql_err)?;
        }

        for ch in chronicles {
            let ch_diff_json = to_json(&ch.difficulty)?;
            let seed_json = to_json(&ch.continuity_seed_json)?;
            tx.execute(
                "INSERT INTO world_chronicle
                 (id, campaign_id, campaign_title, difficulty, total_turns, epilogue_markdown, continuity_seed_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
                params![
                    &ch.id,
                    &campaign.id,
                    &ch.campaign_title,
                    &ch_diff_json,
                    ch.total_turns as i64,
                    &ch.epilogue_markdown,
                    &seed_json,
                    ch.created_at,
                ],
            )
            .map_err(map_sql_err)?;
        }

        for leg in legacies {
            let species_json = to_json(&leg.species)?;
            let class_json = to_json(&leg.class)?;
            let subclass_json = leg.subclass.map(|s| to_json(&s)).transpose()?;
            let sig_items_json = to_json(&leg.signature_items)?;
            let sheet_json = to_json(&leg.sheet_snapshot)?;
            tx.execute(
                "INSERT INTO character_legacy
                 (id, source_campaign_id, character_name, species_json, class_json, subclass_json, final_level, outcome, deeds_summary, signature_items_json, sheet_snapshot_json, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
                params![
                    &leg.id,
                    leg.source_campaign_id.as_deref(),
                    &leg.character_name,
                    &species_json,
                    &class_json,
                    subclass_json.as_deref(),
                    i64::from(leg.final_level),
                    leg.outcome.as_str(),
                    &leg.deeds_summary,
                    &sig_items_json,
                    &sheet_json,
                    leg.created_at,
                ],
            )
            .map_err(map_sql_err)?;
        }

        tx.commit().map_err(map_sql_err)?;
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn raw_execute_for_test(&self, sql: &str) -> Result<usize, CoreError> {
        self.conn.execute(sql, []).map_err(map_sql_err)
    }
}

type CodexRawRow = (
    String,
    String,
    String,
    String,
    String,
    String,
    String,
    i64,
    i64,
    String,
);

fn map_codex_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<CodexRawRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
    ))
}

fn decode_codex_row(r: CodexRawRow) -> Result<CodexEntry, CoreError> {
    Ok(CodexEntry {
        id: r.0,
        campaign_id: r.1,
        category: CodexCategory::from_str(&r.2)?,
        name: r.3,
        summary: r.4,
        tags: from_json(&r.5)?,
        status: r.6,
        first_seen_turn: r.7.max(0) as u64,
        last_updated_turn: r.8.max(0) as u64,
        metadata: from_json(&r.9)?,
    })
}

type ChronicleRawRow = (String, String, String, String, i64, String, String, i64);

fn map_chronicle_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<ChronicleRawRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
    ))
}

fn decode_chronicle_row(r: ChronicleRawRow) -> Result<WorldChronicle, CoreError> {
    Ok(WorldChronicle {
        id: r.0,
        campaign_id: r.1,
        campaign_title: r.2,
        difficulty: from_json(&r.3)?,
        total_turns: r.4.max(0) as u64,
        epilogue_markdown: r.5,
        continuity_seed_json: from_json(&r.6)?,
        created_at: r.7,
    })
}

type LegacyRawRow = (
    String,
    Option<String>,
    String,
    String,
    String,
    Option<String>,
    i64,
    String,
    String,
    String,
    String,
    i64,
);

fn map_legacy_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<LegacyRawRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
        row.get(6)?,
        row.get(7)?,
        row.get(8)?,
        row.get(9)?,
        row.get(10)?,
        row.get(11)?,
    ))
}

fn decode_legacy_row(r: LegacyRawRow) -> Result<CharacterLegacy, CoreError> {
    Ok(CharacterLegacy {
        id: r.0,
        source_campaign_id: r.1,
        character_name: r.2,
        species: from_json(&r.3)?,
        class: from_json(&r.4)?,
        subclass: r.5.as_deref().map(from_json).transpose()?,
        final_level: r.6.clamp(1, 20) as u8,
        outcome: LegacyOutcome::from_str(&r.7)?,
        deeds_summary: r.8,
        signature_items: from_json(&r.9)?,
        sheet_snapshot: from_json(&r.10)?,
        created_at: r.11,
    })
}

fn map_sql_err(err: rusqlite::Error) -> CoreError {
    CoreError::DatabaseError(err.to_string())
}

fn to_json<T: Serialize>(value: &T) -> Result<String, CoreError> {
    serde_json::to_string(value).map_err(|e| CoreError::SerializationError(e.to_string()))
}

fn from_json<T: for<'de> Deserialize<'de>>(raw: &str) -> Result<T, CoreError> {
    serde_json::from_str(raw).map_err(|e| CoreError::SerializationError(e.to_string()))
}

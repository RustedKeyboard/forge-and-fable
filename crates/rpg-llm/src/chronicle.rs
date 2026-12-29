use std::sync::Arc;

use rpg_core::{
    chunk_events_for_chronicle, estimate_tokens, CampaignState, ChronicleChunk, DmPersona,
    GameEvent, WorldChronicle,
};
use serde::{Deserialize, Serialize};

use crate::error::LlmError;
use crate::json_utils::{complete_json_with_repair, merge_cancel_usage};
use crate::provider::LlmProvider;
use crate::types::{CancellationToken, ChatMessage, CompletionRequest, UsageStats};

const MAP_BEATS_SCHEMA: &str = r#"{
  "key_events": ["string"],
  "npc_fates": ["string"],
  "world_changes": ["string"],
  "unresolved_hooks": ["string"],
  "notable_hero_fates": ["string"]
}"#;

const REDUCE_CHRONICLE_SCHEMA: &str = r#"{
  "epilogue_markdown": "string (rich Markdown chronicle with headings, summarizing the campaign arc and hero fates)",
  "continuity_seed": {
    "era_summary": "string (concise 1-2 sentence world status)",
    "major_factions": ["string"],
    "world_changes": ["string"],
    "notable_npcs": ["string"],
    "unresolved_hooks": ["string"],
    "fallen_or_retired_heroes": ["string"]
  }
}"#;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "stage", rename_all = "snake_case")]
pub enum ChronicleStage {
    Chunking,
    MappingChunk {
        chunk_index: usize,
        total_chunks: usize,
        from_turn: u64,
        to_turn: u64,
    },
    Reducing {
        total_beats: usize,
    },
    Completed,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChronicleProgress {
    pub stage: ChronicleStage,
    /// Normalized progress in `0.0..=1.0`.
    pub fraction: f32,
    pub message: String,
}

pub type ChronicleProgressSink = Arc<dyn Fn(ChronicleProgress) + Send + Sync>;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChronicleChunkBeats {
    pub chunk_index: usize,
    pub from_turn: u64,
    pub to_turn: u64,
    #[serde(default)]
    pub key_events: Vec<String>,
    #[serde(default)]
    pub npc_fates: Vec<String>,
    #[serde(default)]
    pub world_changes: Vec<String>,
    #[serde(default)]
    pub unresolved_hooks: Vec<String>,
    #[serde(default)]
    pub notable_hero_fates: Vec<String>,
}

impl ChronicleChunkBeats {
    pub fn total_beat_count(&self) -> usize {
        self.key_events.len()
            + self.npc_fates.len()
            + self.world_changes.len()
            + self.unresolved_hooks.len()
            + self.notable_hero_fates.len()
    }
}

/// Compact structured continuity payload (~300 tokens max) persisted inside
/// `WorldChronicle.continuity_seed_json` for future campaigns in the same world.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ContinuitySeed {
    pub era_summary: String,
    #[serde(default)]
    pub major_factions: Vec<String>,
    #[serde(default)]
    pub world_changes: Vec<String>,
    #[serde(default)]
    pub notable_npcs: Vec<String>,
    #[serde(default)]
    pub unresolved_hooks: Vec<String>,
    #[serde(default)]
    pub fallen_or_retired_heroes: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct ChronicleGenerationRequest<'a> {
    pub chronicle_id: String,
    pub campaign: &'a CampaignState,
    pub events: &'a [GameEvent],
    pub created_at: i64,
    pub persona_override: Option<&'a DmPersona>,
}

impl<'a> ChronicleGenerationRequest<'a> {
    pub fn new(
        chronicle_id: impl Into<String>,
        campaign: &'a CampaignState,
        events: &'a [GameEvent],
        created_at: i64,
    ) -> Self {
        Self {
            chronicle_id: chronicle_id.into(),
            campaign,
            events,
            created_at,
            persona_override: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChronicleGenerationConfig {
    pub chunk_token_budget: usize,
    /// Hard upper bound for serialized `ContinuitySeed` JSON (default: ~300 tokens).
    pub continuity_seed_max_tokens: usize,
    pub map_temperature: Option<f32>,
    pub reduce_temperature: Option<f32>,
    pub map_max_tokens: Option<u32>,
    pub reduce_max_tokens: Option<u32>,
    pub max_repair_attempts: usize,
}

impl Default for ChronicleGenerationConfig {
    fn default() -> Self {
        Self {
            chunk_token_budget: 1_800,
            continuity_seed_max_tokens: 300,
            map_temperature: Some(0.3),
            reduce_temperature: Some(0.7),
            map_max_tokens: Some(600),
            reduce_max_tokens: Some(1_200),
            max_repair_attempts: 1,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GeneratedChronicleResult {
    pub chronicle: WorldChronicle,
    pub continuity_seed: ContinuitySeed,
    pub continuity_seed_tokens: usize,
    pub seed_was_trimmed: bool,
    pub mapped_chunks: Vec<ChronicleChunkBeats>,
    pub usage: UsageStats,
}

#[derive(Debug, Clone, Default, Deserialize)]
struct RawChunkBeats {
    #[serde(default)]
    key_events: Vec<String>,
    #[serde(default)]
    npc_fates: Vec<String>,
    #[serde(default)]
    world_changes: Vec<String>,
    #[serde(default)]
    unresolved_hooks: Vec<String>,
    #[serde(default)]
    notable_hero_fates: Vec<String>,
}

#[derive(Debug, Clone, Deserialize)]
struct RawReduceOutput {
    epilogue_markdown: String,
    continuity_seed: ContinuitySeed,
}

/// Runs the two-pass Map-Reduce Chronicle pipeline:
/// 1. Partitions active (non-rewound) campaign events via `rpg_core::chunk_events_for_chronicle`.
/// 2. **Map pass:** extracts structured story beats per chunk, reporting progress and honoring cancellation.
/// 3. **Reduce pass:** synthesizes a Markdown epilogue and a compact Continuity Seed JSON capped to
///    `config.continuity_seed_max_tokens` (default ~300 tokens).
pub async fn generate_chronicle(
    provider: &dyn LlmProvider,
    request: &ChronicleGenerationRequest<'_>,
    config: ChronicleGenerationConfig,
    cancel: CancellationToken,
    on_progress: Option<ChronicleProgressSink>,
) -> Result<GeneratedChronicleResult, LlmError> {
    if cancel.is_cancelled() {
        return Err(LlmError::Cancelled {
            partial_narrative: String::new(),
            usage: UsageStats::default(),
        });
    }

    emit_progress(
        &on_progress,
        ChronicleStage::Chunking,
        0.05,
        "Partitioning active campaign timeline into chronicle chunks...".to_string(),
    );

    let chunks = chunk_events_for_chronicle(request.events, config.chunk_token_budget)
        .map_err(|err| LlmError::PromptError(format!("failed to chunk chronicle events: {err}")))?;

    let mut total_usage = UsageStats::default();
    let total_chunks = chunks.len();
    let mut mapped_chunks = Vec::with_capacity(total_chunks);

    // Pass 1 — Map: extract structured narrative beats from each token-bounded chunk.
    for (idx, chunk) in chunks.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(LlmError::Cancelled {
                partial_narrative: String::new(),
                usage: total_usage,
            });
        }

        let fraction = 0.10 + (0.60 * (idx as f32 / total_chunks.max(1) as f32));
        emit_progress(
            &on_progress,
            ChronicleStage::MappingChunk {
                chunk_index: idx,
                total_chunks,
                from_turn: chunk.from_turn,
                to_turn: chunk.to_turn,
            },
            fraction,
            format!(
                "Extracting beats from chronicle chunk {}/{} (turns {}–{})...",
                idx + 1,
                total_chunks,
                chunk.from_turn,
                chunk.to_turn
            ),
        );

        let messages = build_map_chunk_messages(request.campaign, chunk, idx, total_chunks);
        let mut req = CompletionRequest::new(messages).with_json_mode(true);
        if let Some(temp) = config.map_temperature {
            req = req.with_temperature(temp);
        }
        if let Some(max_tokens) = config.map_max_tokens {
            req = req.with_max_tokens(max_tokens);
        }

        match complete_json_with_repair::<RawChunkBeats, _>(
            provider,
            req,
            MAP_BEATS_SCHEMA,
            config.max_repair_attempts,
            cancel.clone(),
            |_| Ok(()),
        )
        .await
        {
            Ok(outcome) => {
                total_usage.accumulate(&outcome.usage);
                mapped_chunks.push(ChronicleChunkBeats {
                    chunk_index: chunk.chunk_index,
                    from_turn: chunk.from_turn,
                    to_turn: chunk.to_turn,
                    key_events: clean_list(outcome.value.key_events),
                    npc_fates: clean_list(outcome.value.npc_fates),
                    world_changes: clean_list(outcome.value.world_changes),
                    unresolved_hooks: clean_list(outcome.value.unresolved_hooks),
                    notable_hero_fates: clean_list(outcome.value.notable_hero_fates),
                });
            }
            Err(err @ LlmError::Cancelled { .. }) => {
                return Err(merge_cancel_usage(err, &total_usage));
            }
            Err(LlmError::InvalidStateJson(_)) => {
                // Resilient fallback so a single malformed map chunk does not abort a long campaign.
                mapped_chunks.push(fallback_beats_from_chunk(chunk));
            }
            Err(err) => return Err(err),
        }
    }

    if cancel.is_cancelled() {
        return Err(LlmError::Cancelled {
            partial_narrative: String::new(),
            usage: total_usage,
        });
    }

    let total_beats: usize = mapped_chunks.iter().map(|b| b.total_beat_count()).sum();
    emit_progress(
        &on_progress,
        ChronicleStage::Reducing { total_beats },
        0.80,
        format!("Synthesizing campaign epilogue and continuity seed from {total_beats} beats..."),
    );

    // Pass 2 — Reduce: synthesize Markdown epilogue + ~300-token Continuity Seed JSON.
    let persona = request.persona_override.unwrap_or(&request.campaign.persona);
    let reduce_messages = build_reduce_messages(
        request.campaign,
        persona,
        &mapped_chunks,
        config.continuity_seed_max_tokens,
    );
    let mut reduce_req = CompletionRequest::new(reduce_messages).with_json_mode(true);
    if let Some(temp) = config.reduce_temperature {
        reduce_req = reduce_req.with_temperature(temp);
    }
    if let Some(max_tokens) = config.reduce_max_tokens {
        reduce_req = reduce_req.with_max_tokens(max_tokens);
    }

    let reduce_outcome = complete_json_with_repair::<RawReduceOutput, _>(
        provider,
        reduce_req,
        REDUCE_CHRONICLE_SCHEMA,
        config.max_repair_attempts,
        cancel,
        |out| {
            if out.epilogue_markdown.trim().is_empty() {
                return Err("epilogue_markdown must be non-empty".into());
            }
            if out.continuity_seed.era_summary.trim().is_empty() {
                return Err("continuity_seed.era_summary must be non-empty".into());
            }
            Ok(())
        },
    )
    .await
    .map_err(|err| merge_cancel_usage(err, &total_usage))?;

    total_usage.accumulate(&reduce_outcome.usage);

    let epilogue_markdown = reduce_outcome.value.epilogue_markdown.trim().to_string();
    let mut seed = normalize_seed(reduce_outcome.value.continuity_seed);
    let (continuity_seed_tokens, seed_was_trimmed) =
        enforce_continuity_seed_budget(&mut seed, config.continuity_seed_max_tokens);
    let continuity_seed_json = serde_json::to_value(&seed)
        .map_err(|err| LlmError::InvalidStateJson(format!("failed to serialize continuity seed: {err}")))?;

    let chronicle = WorldChronicle {
        id: request.chronicle_id.clone(),
        campaign_id: request.campaign.campaign_id.clone(),
        campaign_title: request.campaign.title.clone(),
        difficulty: request.campaign.difficulty,
        total_turns: request.campaign.turn_index,
        epilogue_markdown,
        continuity_seed_json,
        created_at: request.created_at,
    };

    emit_progress(
        &on_progress,
        ChronicleStage::Completed,
        1.0,
        "Campaign chronicle and continuity seed completed.".to_string(),
    );

    Ok(GeneratedChronicleResult {
        chronicle,
        continuity_seed: seed,
        continuity_seed_tokens,
        seed_was_trimmed,
        mapped_chunks,
        usage: total_usage,
    })
}

fn emit_progress(
    sink: &Option<ChronicleProgressSink>,
    stage: ChronicleStage,
    fraction: f32,
    message: String,
) {
    if let Some(cb) = sink {
        cb(ChronicleProgress {
            stage,
            fraction: fraction.clamp(0.0, 1.0),
            message,
        });
    }
}

fn build_map_chunk_messages(
    campaign: &CampaignState,
    chunk: &ChronicleChunk,
    chunk_index: usize,
    total_chunks: usize,
) -> Vec<ChatMessage> {
    let mut digest_lines = String::new();
    for ev in &chunk.events {
        digest_lines.push_str(&format!(
            "- [Turn {} | {}] {}\n",
            ev.turn_index, ev.event_type, ev.text
        ));
    }

    let system = format!(
        "You are the Chronicle Archivist (Map pass) for Forge & Fable.\n\
         Extract ONLY factual story beats from the supplied campaign event slice. \
         Do not invent events not supported by the log. Keep each bullet concise (<= 20 words).\n\
         Output ONLY a valid JSON object matching:\n{MAP_BEATS_SCHEMA}"
    );

    let user = format!(
        "Campaign: {} (Difficulty: {:?})\n\
         Chunk {}/{} covering turns {}–{}:\n\n{digest_lines}",
        campaign.title,
        campaign.difficulty,
        chunk_index + 1,
        total_chunks,
        chunk.from_turn,
        chunk.to_turn
    );

    vec![ChatMessage::system(system), ChatMessage::user(user)]
}

fn build_reduce_messages(
    campaign: &CampaignState,
    persona: &DmPersona,
    mapped_chunks: &[ChronicleChunkBeats],
    seed_max_tokens: usize,
) -> Vec<ChatMessage> {
    let party_summary: Vec<String> = campaign
        .party
        .iter()
        .map(|pc| {
            format!(
                "{} (L{} {:?} {:?}, HP {}/{}, conditions: {:?})",
                pc.name, pc.level, pc.species, pc.class, pc.current_hp, pc.max_hp, pc.conditions
            )
        })
        .collect();

    let beats_json =
        serde_json::to_string_pretty(mapped_chunks).unwrap_or_else(|_| "[]".to_string());
    let world_flags_json =
        serde_json::to_string(&campaign.world_flags).unwrap_or_else(|_| "{}".to_string());

    let system = format!(
        "You are the Chronicle Bard (Reduce pass) for Forge & Fable.\n\
         Voice guidance from active DM Persona '{}': {}\n\
         Synthesize the mapped campaign beats into:\n\
         1. `epilogue_markdown`: a cohesive Markdown campaign epilogue with headings (# Title, ## Turning Points, ## Fate of the Heroes, ## Legacy).\n\
         2. `continuity_seed`: a compact JSON continuity seed strictly under {seed_max_tokens} tokens (~{} characters) so future campaigns in this world can inherit its consequences.\n\
         Output ONLY a valid JSON object matching:\n{REDUCE_CHRONICLE_SCHEMA}",
        persona.name,
        persona.style_prompt,
        seed_max_tokens.saturating_mul(4)
    );

    let user = format!(
        "Campaign Title: {}\n\
         Difficulty: {:?}\n\
         Total Turns: {}\n\
         Permadeath Triggered: {}\n\
         Party Status: [{}]\n\
         Completed Quests: {:?}\n\
         Active Unresolved Quests: {:?}\n\
         World Flags: {world_flags_json}\n\n\
         Mapped Story Beats:\n{beats_json}",
        campaign.title,
        campaign.difficulty,
        campaign.turn_index,
        campaign.permadeath_triggered,
        party_summary.join("; "),
        campaign.completed_quests,
        campaign.active_quests
    );

    vec![ChatMessage::system(system), ChatMessage::user(user)]
}

fn clean_list(items: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        let trimmed = item.trim();
        if !trimmed.is_empty() && !out.iter().any(|existing: &String| existing == trimmed) {
            out.push(trimmed.to_string());
        }
    }
    out
}

fn fallback_beats_from_chunk(chunk: &ChronicleChunk) -> ChronicleChunkBeats {
    let key_events: Vec<String> = chunk
        .events
        .iter()
        .take(5)
        .map(|ev| truncate_chars(&ev.text, 120))
        .collect();
    ChronicleChunkBeats {
        chunk_index: chunk.chunk_index,
        from_turn: chunk.from_turn,
        to_turn: chunk.to_turn,
        key_events,
        npc_fates: Vec::new(),
        world_changes: Vec::new(),
        unresolved_hooks: Vec::new(),
        notable_hero_fates: Vec::new(),
    }
}

fn normalize_seed(seed: ContinuitySeed) -> ContinuitySeed {
    ContinuitySeed {
        era_summary: seed.era_summary.trim().to_string(),
        major_factions: clean_list(seed.major_factions),
        world_changes: clean_list(seed.world_changes),
        notable_npcs: clean_list(seed.notable_npcs),
        unresolved_hooks: clean_list(seed.unresolved_hooks),
        fallen_or_retired_heroes: clean_list(seed.fallen_or_retired_heroes),
    }
}

/// Deterministically trims `ContinuitySeed` until its compact JSON representation fits within `max_tokens`.
pub(crate) fn enforce_continuity_seed_budget(
    seed: &mut ContinuitySeed,
    max_tokens: usize,
) -> (usize, bool) {
    let budget = max_tokens.max(1);
    let initial_tokens = seed_token_count(seed);
    if initial_tokens <= budget {
        return (initial_tokens, false);
    }

    // Step 1: Drop trailing list entries round-robin (least-critical hooks first) while keeping >= 1 per populated list.
    loop {
        let tokens = seed_token_count(seed);
        if tokens <= budget {
            return (tokens, true);
        }
        let mut removed_any = false;
        for field_idx in 0..5 {
            let popped = {
                let list = seed_list_mut(seed, field_idx);
                if list.len() > 1 {
                    list.pop();
                    true
                } else {
                    false
                }
            };
            if popped {
                removed_any = true;
                let tokens = seed_token_count(seed);
                if tokens <= budget {
                    return (tokens, true);
                }
            }
        }
        if !removed_any {
            break;
        }
    }

    // Step 2: Compact individual list item strings.
    for max_len in [96usize, 64, 40] {
        let tokens = seed_token_count(seed);
        if tokens <= budget {
            return (tokens, true);
        }
        for field_idx in 0..5 {
            for item in seed_list_mut(seed, field_idx).iter_mut() {
                if item.chars().count() > max_len {
                    *item = truncate_chars(item, max_len);
                }
            }
        }
    }

    // Step 3: Drop remaining single-entry lists if still above budget.
    for field_idx in 0..5 {
        let tokens = seed_token_count(seed);
        if tokens <= budget {
            return (tokens, true);
        }
        seed_list_mut(seed, field_idx).clear();
    }

    // Step 4: Trim `era_summary` as final guard.
    while seed_token_count(seed) > budget && !seed.era_summary.is_empty() {
        let current_chars = seed.era_summary.chars().count();
        let next_chars = current_chars.saturating_sub(24);
        seed.era_summary = if next_chars == 0 {
            String::new()
        } else {
            truncate_chars(&seed.era_summary, next_chars)
        };
    }

    (seed_token_count(seed), true)
}

fn seed_list_mut(seed: &mut ContinuitySeed, idx: usize) -> &mut Vec<String> {
    match idx {
        0 => &mut seed.unresolved_hooks,
        1 => &mut seed.notable_npcs,
        2 => &mut seed.major_factions,
        3 => &mut seed.world_changes,
        _ => &mut seed.fallen_or_retired_heroes,
    }
}

fn seed_token_count(seed: &ContinuitySeed) -> usize {
    let serialized = serde_json::to_string(seed).unwrap_or_default();
    estimate_tokens(&serialized)
}

fn truncate_chars(s: &str, max_chars: usize) -> String {
    let count = s.chars().count();
    if count <= max_chars {
        return s.to_string();
    }
    if max_chars <= 3 {
        return s.chars().take(max_chars).collect();
    }
    let mut out: String = s.chars().take(max_chars - 3).collect();
    if let Some(last_space) = out.rfind(' ') {
        if last_space > (max_chars / 2) {
            out.truncate(last_space);
        }
    }
    out.push_str("...");
    out
}

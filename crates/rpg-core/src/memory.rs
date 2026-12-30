use serde::{Deserialize, Serialize};
use std::str::FromStr;

use crate::events::{active_timeline, GameEvent, GameEventPayload};
use crate::CoreError;

/// Deterministic ~4-characters-per-token estimator for offline memory & chronicle budgeting.
pub fn estimate_tokens(text: &str) -> usize {
    let chars = text.chars().count();
    if chars == 0 {
        0
    } else {
        chars.div_ceil(4)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RollingSummary {
    pub id: String,
    pub campaign_id: String,
    pub from_turn: u64,
    pub to_turn: u64,
    pub summary_text: String,
    pub token_estimate: usize,
    pub created_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CodexCategory {
    Npc,
    Location,
    Faction,
    Quest,
    Lore,
    Item,
    Monster,
}

impl CodexCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Npc => "npc",
            Self::Location => "location",
            Self::Faction => "faction",
            Self::Quest => "quest",
            Self::Lore => "lore",
            Self::Item => "item",
            Self::Monster => "monster",
        }
    }
}

impl FromStr for CodexCategory {
    type Err = CoreError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "npc" => Ok(Self::Npc),
            "location" => Ok(Self::Location),
            "faction" => Ok(Self::Faction),
            "quest" => Ok(Self::Quest),
            "lore" => Ok(Self::Lore),
            "item" => Ok(Self::Item),
            "monster" => Ok(Self::Monster),
            other => Err(CoreError::SerializationError(format!(
                "unknown codex category: {other}"
            ))),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CodexEntry {
    pub id: String,
    pub campaign_id: String,
    pub category: CodexCategory,
    pub name: String,
    pub summary: String,
    pub tags: Vec<String>,
    pub status: String,
    pub first_seen_turn: u64,
    pub last_updated_turn: u64,
    pub metadata: serde_json::Value,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotTurnEntry {
    pub seq: u64,
    pub turn_index: u64,
    pub event_type: String,
    pub summary: String,
    pub narrative_text: Option<String>,
}

/// Assembled 3-tier memory payload (Hot recent turns, Warm rolling summaries, Cold Codex entries).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TieredMemoryView {
    pub hot_window_turns: u64,
    pub hot_events: Vec<HotTurnEntry>,
    pub warm_summaries: Vec<RollingSummary>,
    pub cold_codex: Vec<CodexEntry>,
    pub estimated_tokens: usize,
}

pub fn build_tiered_memory(
    events: &[GameEvent],
    summaries: &[RollingSummary],
    codex: &[CodexEntry],
    hot_window_turns: u64,
    keyword_hints: &[&str],
) -> Result<TieredMemoryView, CoreError> {
    let timeline = active_timeline(events)?;
    let max_turn = timeline.last().map(|e| e.turn_index).unwrap_or(0);
    let min_hot_turn = if hot_window_turns == 0 {
        u64::MAX
    } else {
        max_turn.saturating_sub(hot_window_turns.saturating_sub(1))
    };

    let mut hot_events = Vec::new();
    let mut total_tokens = 0usize;

    for ev in &timeline {
        if ev.turn_index < min_hot_turn {
            continue;
        }
        if matches!(ev.payload, GameEventPayload::CampaignCreated { .. }) {
            continue;
        }
        let summary = summarize_event(ev);
        total_tokens += estimate_tokens(&summary);
        if let Some(ref narr) = ev.narrative_text {
            total_tokens += estimate_tokens(narr);
        }
        hot_events.push(HotTurnEntry {
            seq: ev.seq,
            turn_index: ev.turn_index,
            event_type: ev.event_type.clone(),
            summary,
            narrative_text: ev.narrative_text.clone(),
        });
    }

    let mut warm_summaries = summaries.to_vec();
    warm_summaries.sort_by_key(|s| (s.from_turn, s.to_turn));
    for s in &warm_summaries {
        total_tokens += if s.token_estimate > 0 {
            s.token_estimate
        } else {
            estimate_tokens(&s.summary_text)
        };
    }

    let lowered_hints: Vec<String> = keyword_hints
        .iter()
        .map(|h| h.trim().to_ascii_lowercase())
        .filter(|h| !h.is_empty())
        .collect();

    let mut cold_codex: Vec<CodexEntry> = if lowered_hints.is_empty() {
        codex.to_vec()
    } else {
        codex
            .iter()
            .filter(|entry| {
                let hay_name = entry.name.to_ascii_lowercase();
                let hay_summary = entry.summary.to_ascii_lowercase();
                let hay_status = entry.status.to_ascii_lowercase();
                lowered_hints.iter().any(|hint| {
                    hay_name.contains(hint)
                        || hay_summary.contains(hint)
                        || hay_status.contains(hint)
                        || entry
                            .tags
                            .iter()
                            .any(|t| t.to_ascii_lowercase().contains(hint))
                })
            })
            .cloned()
            .collect()
    };
    cold_codex.sort_by(|a, b| {
        b.last_updated_turn
            .cmp(&a.last_updated_turn)
            .then_with(|| a.name.cmp(&b.name))
    });
    for entry in &cold_codex {
        total_tokens += estimate_tokens(&entry.name) + estimate_tokens(&entry.summary);
    }

    Ok(TieredMemoryView {
        hot_window_turns,
        hot_events,
        warm_summaries,
        cold_codex,
        estimated_tokens: total_tokens,
    })
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChronicleEventDigest {
    pub seq: u64,
    pub turn_index: u64,
    pub event_type: String,
    pub text: String,
    pub estimated_tokens: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChronicleChunk {
    pub chunk_index: usize,
    pub from_turn: u64,
    pub to_turn: u64,
    pub estimated_tokens: usize,
    pub events: Vec<ChronicleEventDigest>,
}

/// Partitions the active (non-rewound) campaign event log into token-bounded chunks
/// for Milestone 2B's two-pass Map-Reduce `generate_chronicle()`.
pub fn chunk_events_for_chronicle(
    events: &[GameEvent],
    max_tokens_per_chunk: usize,
) -> Result<Vec<ChronicleChunk>, CoreError> {
    let timeline = active_timeline(events)?;
    let budget = max_tokens_per_chunk.max(1);

    let digests: Vec<ChronicleEventDigest> = timeline
        .into_iter()
        .map(|ev| {
            let text = summarize_event_for_chronicle(ev);
            let estimated_tokens = estimate_tokens(&text).max(1);
            ChronicleEventDigest {
                seq: ev.seq,
                turn_index: ev.turn_index,
                event_type: ev.event_type.clone(),
                text,
                estimated_tokens,
            }
        })
        .collect();

    let mut chunks: Vec<ChronicleChunk> = Vec::new();
    let mut current_events: Vec<ChronicleEventDigest> = Vec::new();
    let mut current_tokens: usize = 0;

    for digest in digests {
        if !current_events.is_empty() && current_tokens + digest.estimated_tokens > budget {
            let from_turn = current_events.first().map(|e| e.turn_index).unwrap_or(0);
            let to_turn = current_events.last().map(|e| e.turn_index).unwrap_or(0);
            chunks.push(ChronicleChunk {
                chunk_index: chunks.len(),
                from_turn,
                to_turn,
                estimated_tokens: current_tokens,
                events: std::mem::take(&mut current_events),
            });
            current_tokens = 0;
        }

        current_tokens += digest.estimated_tokens;
        current_events.push(digest);
    }

    if !current_events.is_empty() {
        let from_turn = current_events.first().map(|e| e.turn_index).unwrap_or(0);
        let to_turn = current_events.last().map(|e| e.turn_index).unwrap_or(0);
        chunks.push(ChronicleChunk {
            chunk_index: chunks.len(),
            from_turn,
            to_turn,
            estimated_tokens: current_tokens,
            events: current_events,
        });
    }

    Ok(chunks)
}

fn summarize_event(ev: &GameEvent) -> String {
    match &ev.payload {
        GameEventPayload::CampaignCreated {
            title,
            difficulty,
            initial_party,
            ..
        } => {
            let names: Vec<&str> = initial_party.iter().map(|c| c.name.as_str()).collect();
            format!(
                "Campaign '{title}' created ({difficulty:?}) with party [{}].",
                names.join(", ")
            )
        }
        GameEventPayload::TurnNarrative {
            player_intent,
            scene,
            ..
        } => format!(
            "Turn {} [{} / {:?}]: Player: {}",
            ev.turn_index,
            scene.biome.as_snake_case(),
            scene.mood,
            player_intent
        ),
        GameEventPayload::DiceRolled {
            actor_id,
            label,
            outcome,
        } => format!(
            "{actor_id} rolled {label}: total {} (kept {:?}).",
            outcome.total, outcome.kept
        ),
        GameEventPayload::CombatStarted { combatants } => {
            let names: Vec<&str> = combatants.iter().map(|c| c.name.as_str()).collect();
            format!("Combat started with [{}].", names.join(", "))
        }
        GameEventPayload::CombatTurnAdvanced => "Combat turn advanced.".to_string(),
        GameEventPayload::DamageApplied { target_id, amount } => {
            format!("{target_id} took {amount} damage.")
        }
        GameEventPayload::HealingApplied { target_id, amount } => {
            format!("{target_id} healed {amount} HP.")
        }
        GameEventPayload::ConditionChanged {
            target_id,
            condition,
            added,
        } => {
            let verb = if *added { "gained" } else { "cleared" };
            format!("{target_id} {verb} condition {condition:?}.")
        }
        GameEventPayload::CombatEnded => "Combat ended.".to_string(),
        GameEventPayload::ItemTransferred {
            character_id,
            item,
            added,
        } => {
            let verb = if *added { "received" } else { "lost" };
            format!("{character_id} {verb} item '{}'.", item.name)
        }
        GameEventPayload::GoldChanged {
            character_id,
            delta,
        } => format!("{character_id} gold changed by {delta:+} gp."),
        GameEventPayload::XpAwarded {
            character_id,
            amount,
        } => format!("{character_id} gained {amount} XP."),
        GameEventPayload::RestTaken {
            character_id,
            kind,
            hp_restored,
            ..
        } => format!("{character_id} completed {kind:?} (+{hp_restored} HP)."),
        GameEventPayload::CharacterLeveledUp {
            character_id,
            new_level,
            hp_gained,
            subclass,
            ..
        } => format!(
            "{character_id} reached level {new_level} (+{hp_gained} max HP, subclass: {subclass:?})."
        ),
        GameEventPayload::WorldFlagSet { key, value } => {
            format!("World flag '{key}' set to {value}.")
        }
        GameEventPayload::QuestUpdated { quest, completed } => {
            let status = if *completed { "completed" } else { "accepted" };
            format!("Quest '{quest}' {status}.")
        }
        GameEventPayload::PartyMemberJoined { character } => format!(
            "{} (L{} {:?} {:?}) joined the party.",
            character.name, character.level, character.species, character.class
        ),
        GameEventPayload::TurnRewound {
            reverted_turn_index,
            restored_turn_index,
            ..
        } => format!("Rewound turn {reverted_turn_index} to {restored_turn_index}."),
    }
}

fn summarize_event_for_chronicle(ev: &GameEvent) -> String {
    let base = summarize_event(ev);
    if let GameEventPayload::TurnNarrative { narrative, .. } = &ev.payload {
        format!("{base} Narrative: {narrative}")
    } else if let Some(ref narr) = ev.narrative_text {
        if !narr.is_empty() {
            format!("{base} {narr}")
        } else {
            base
        }
    } else {
        base
    }
}

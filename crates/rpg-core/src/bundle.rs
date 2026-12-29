use serde::{Deserialize, Serialize};

use crate::events::{replay_campaign_events, CampaignRecord, GameEvent};
use crate::memory::{CodexEntry, RollingSummary};
use crate::meta::{CharacterLegacy, CustomEntity, WorldChronicle};
use crate::storage::CampaignStore;
use crate::CoreError;

pub const CAMPAIGN_BUNDLE_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CampaignBundle {
    pub schema_version: u32,
    pub exported_at_epoch_s: i64,
    pub campaign: CampaignRecord,
    pub events: Vec<GameEvent>,
    pub rolling_summaries: Vec<RollingSummary>,
    pub codex_entries: Vec<CodexEntry>,
    pub custom_entities: Vec<CustomEntity>,
    pub world_chronicles: Vec<WorldChronicle>,
    pub character_legacies: Vec<CharacterLegacy>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ImportStrategy {
    /// Fail with `CampaignAlreadyExists` if the bundle's campaign ID is already present.
    FailIfExists,
    /// Re-key the campaign and its owned child records under a brand new campaign ID.
    CloneWithNewId(String),
}

/// Exports a full, self-contained versioned campaign bundle from SQLite.
pub fn export_campaign_bundle(
    store: &CampaignStore,
    campaign_id: &str,
    exported_at_epoch_s: i64,
) -> Result<CampaignBundle, CoreError> {
    let campaign = store.get_campaign_record(campaign_id)?;
    let events = store.list_events(campaign_id)?;
    let rolling_summaries = store.list_rolling_summaries(campaign_id)?;
    let codex_entries = store.list_codex_entries(campaign_id, None)?;
    let custom_entities = store.list_custom_entities_for_campaign(campaign_id)?;
    let world_chronicles = store.list_world_chronicles(Some(campaign_id))?;
    let character_legacies = store.list_character_legacies(Some(campaign_id))?;

    Ok(CampaignBundle {
        schema_version: CAMPAIGN_BUNDLE_SCHEMA_VERSION,
        exported_at_epoch_s,
        campaign,
        events,
        rolling_summaries,
        codex_entries,
        custom_entities,
        world_chronicles,
        character_legacies,
    })
}

pub fn export_campaign_bundle_json(
    store: &CampaignStore,
    campaign_id: &str,
    exported_at_epoch_s: i64,
) -> Result<String, CoreError> {
    let bundle = export_campaign_bundle(store, campaign_id, exported_at_epoch_s)?;
    serde_json::to_string_pretty(&bundle)
        .map_err(|e| CoreError::SerializationError(e.to_string()))
}

/// Validates and atomically imports a versioned `CampaignBundle` into SQLite.
/// Returns the imported campaign ID.
pub fn import_campaign_bundle(
    store: &mut CampaignStore,
    mut bundle: CampaignBundle,
    strategy: ImportStrategy,
) -> Result<String, CoreError> {
    if bundle.schema_version != CAMPAIGN_BUNDLE_SCHEMA_VERSION {
        return Err(CoreError::UnsupportedBundleVersion {
            found: bundle.schema_version,
            supported: CAMPAIGN_BUNDLE_SCHEMA_VERSION,
        });
    }

    bundle.campaign.persona.validate()?;

    // Verify deterministic event replay BEFORE touching SQLite.
    let replayed = replay_campaign_events(&bundle.events)?;
    bundle.campaign.current_turn = replayed.turn_index;

    // Re-clamp all custom entities against SRD CR bands on import.
    for entity in &mut bundle.custom_entities {
        entity.clamp_in_place();
    }

    let target_campaign_id = match strategy {
        ImportStrategy::FailIfExists => {
            if store.campaign_exists(&bundle.campaign.id)? {
                return Err(CoreError::CampaignAlreadyExists(bundle.campaign.id.clone()));
            }
            bundle.campaign.id.clone()
        }
        ImportStrategy::CloneWithNewId(new_id) => {
            if new_id.trim().is_empty() {
                return Err(CoreError::InvalidEventStream(
                    "new campaign id cannot be empty".into(),
                ));
            }
            if store.campaign_exists(&new_id)? {
                return Err(CoreError::CampaignAlreadyExists(new_id));
            }
            rekey_bundle(&mut bundle, &new_id);
            new_id
        }
    };

    store.import_bundle_atomic(
        &bundle.campaign,
        &bundle.events,
        &bundle.rolling_summaries,
        &bundle.codex_entries,
        &bundle.custom_entities,
        &bundle.world_chronicles,
        &bundle.character_legacies,
    )?;

    Ok(target_campaign_id)
}

pub fn import_campaign_bundle_json(
    store: &mut CampaignStore,
    json: &str,
    strategy: ImportStrategy,
) -> Result<String, CoreError> {
    let bundle: CampaignBundle =
        serde_json::from_str(json).map_err(|e| CoreError::SerializationError(e.to_string()))?;
    import_campaign_bundle(store, bundle, strategy)
}

fn rekey_bundle(bundle: &mut CampaignBundle, new_campaign_id: &str) {
    bundle.campaign.id = new_campaign_id.to_string();
    for ev in &mut bundle.events {
        ev.campaign_id = new_campaign_id.to_string();
    }
    for s in &mut bundle.rolling_summaries {
        s.id = format!("{new_campaign_id}__{}", s.id);
        s.campaign_id = new_campaign_id.to_string();
    }
    for c in &mut bundle.codex_entries {
        c.id = format!("{new_campaign_id}__{}", c.id);
        c.campaign_id = new_campaign_id.to_string();
    }
    for e in &mut bundle.custom_entities {
        e.id = format!("{new_campaign_id}__{}", e.id);
        e.source_campaign_id = Some(new_campaign_id.to_string());
    }
    for ch in &mut bundle.world_chronicles {
        ch.id = format!("{new_campaign_id}__{}", ch.id);
        ch.campaign_id = new_campaign_id.to_string();
    }
    for leg in &mut bundle.character_legacies {
        leg.id = format!("{new_campaign_id}__{}", leg.id);
        leg.source_campaign_id = Some(new_campaign_id.to_string());
    }
}

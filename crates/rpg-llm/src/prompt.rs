use rpg_core::{
    Biome, CampaignState, CharacterSheet, CombatState, CustomEntity, GameMode, TieredMemoryView,
    WorldChronicle,
};

use crate::error::LlmError;
use crate::types::ChatMessage;

/// Embedded pre-seeded 5-layer Milestone 2A system prompt template.
pub const SYSTEM_TURN_TEMPLATE: &str = include_str!("../prompts/system_turn_template.md");

const LAYER_5_MARKER: &str = "=== LAYER 5: UNTRUSTED PLAYER INPUT ===";

/// Authoritative context assembled from `rpg-core` for building a 5-layer turn prompt.
#[derive(Debug, Clone)]
pub struct TurnPromptInput<'a> {
    pub campaign: &'a CampaignState,
    pub memory: &'a TieredMemoryView,
    pub player_input: &'a str,
    pub active_character_id: Option<&'a str>,
    pub continuity_chronicle: Option<&'a WorldChronicle>,
    pub encounter_pool: &'a [CustomEntity],
    pub last_engine_events: &'a [String],
    pub dynamic_tone_cue: Option<&'a str>,
    pub graphics_modular: bool,
}

impl<'a> TurnPromptInput<'a> {
    pub fn new(
        campaign: &'a CampaignState,
        memory: &'a TieredMemoryView,
        player_input: &'a str,
    ) -> Self {
        Self {
            campaign,
            memory,
            player_input,
            active_character_id: None,
            continuity_chronicle: None,
            encounter_pool: &[],
            last_engine_events: &[],
            dynamic_tone_cue: None,
            graphics_modular: true,
        }
    }
}

/// Strips the leading HTML metadata comment from `system_turn_template.md` while
/// preserving all 5 layers and exact ordering verbatim.
fn template_body() -> &'static str {
    let trimmed = SYSTEM_TURN_TEMPLATE.trim_start();
    if let Some(rest) = trimmed.strip_prefix("<!--") {
        if let Some(end_idx) = rest.find("-->") {
            return rest[end_idx + 3..].trim_start_matches(['\r', '\n']);
        }
    }
    trimmed
}

/// Single party member's untrusted action intent for multiplayer Exploration gathering
/// or Combat turn resolution.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartyIntentEntry<'a> {
    pub character_name: &'a str,
    pub player_name: Option<&'a str>,
    pub intent_text: &'a str,
}

impl<'a> PartyIntentEntry<'a> {
    pub fn new(character_name: &'a str, intent_text: &'a str) -> Self {
        Self {
            character_name,
            player_name: None,
            intent_text,
        }
    }

    pub fn with_player_name(mut self, player_name: Option<&'a str>) -> Self {
        self.player_name = player_name;
        self
    }
}

/// Sanitizes a character or player label for safe inclusion inside the Layer 5 intent block
/// (neutralizes `<player_intent>` tags, collapses line breaks / control chars, and bounds length).
fn sanitize_speaker_label(raw: &str) -> String {
    let tag_safe = sanitize_player_intent(raw);
    let cleaned: String = tag_safe
        .chars()
        .map(|c| {
            if c.is_control() || c == '\r' || c == '\n' {
                ' '
            } else {
                c
            }
        })
        .collect();
    let collapsed = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");
    collapsed.chars().take(64).collect()
}

/// Formats one or more party member intents into a single sanitized, tag-breakout-safe block
/// suitable for `TurnPromptInput::player_input` (wrapped inside Layer 5's `<player_intent>` fence).
///
/// Every character name, optional player name, and intent body is neutralized against
/// `<player_intent>` / `</player_intent>` tag breakout and control-character spoofing.
pub fn format_party_intents(intents: &[PartyIntentEntry<'_>]) -> String {
    let mut lines: Vec<String> = Vec::with_capacity(intents.len());

    for entry in intents {
        let intent = sanitize_player_intent(entry.intent_text);
        if intent.is_empty() {
            continue;
        }
        let char_label = sanitize_speaker_label(entry.character_name);
        let char_display = if char_label.is_empty() {
            "Adventurer".to_string()
        } else {
            char_label
        };

        let speaker = match entry
            .player_name
            .map(sanitize_speaker_label)
            .filter(|p| !p.is_empty() && !p.eq_ignore_ascii_case(&char_display))
        {
            Some(player) => format!("{char_display} ({player})"),
            None => char_display,
        };

        // Indent any embedded newlines in the intent so a guest cannot forge another
        // `- CharacterName:` bullet line inside the party block.
        let indented_intent = intent.replace('\n', "\n  ");
        lines.push(format!("- {speaker}: {indented_intent}"));
    }

    if lines.is_empty() {
        return String::new();
    }

    if lines.len() == 1 {
        format!("[Party Action]\n{}", lines[0])
    } else {
        format!(
            "[Party Actions — Simultaneous Turn ({} characters)]\n{}",
            lines.len(),
            lines.join("\n")
        )
    }
}

/// Neutralizes `<player_intent>` / `</player_intent>` tags (any ASCII casing) inside
/// untrusted user text so player attempts cannot break out of the Layer 5 fence.
pub fn sanitize_player_intent(raw: &str) -> String {
    let mut result = String::with_capacity(raw.len());
    let mut cursor = 0usize;
    let bytes = raw.as_bytes();

    while cursor < bytes.len() {
        if bytes[cursor] == b'<' {
            let rest = &raw[cursor..];
            if let Some(close_rel) = rest.find('>') {
                let tag_inner = rest[1..close_rel].trim();
                let lowered = tag_inner.to_ascii_lowercase();
                if lowered == "player_intent" || lowered == "/player_intent" {
                    result.push('[');
                    result.push_str(tag_inner);
                    result.push(']');
                    cursor += close_rel + 1;
                    continue;
                }
            }
        }
        let ch = raw[cursor..].chars().next().unwrap();
        result.push(ch);
        cursor += ch.len_utf8();
    }

    result.trim().to_string()
}

/// Builds the full 5-layer prompt text from `prompts/system_turn_template.md`.
pub fn build_turn_prompt(input: &TurnPromptInput<'_>) -> Result<String, LlmError> {
    let persona = &input.campaign.persona;
    let difficulty = input.campaign.difficulty;
    let diff_profile = difficulty.profile();

    let verbosity = enum_snake_case(&persona.verbosity)?;
    let lethality = enum_snake_case(&persona.lethality)?;
    let pacing = enum_snake_case(&persona.pacing)?;
    let difficulty_tier = enum_snake_case(&difficulty)?;

    let narration_rules = if persona.narration_rules.is_empty() {
        "- Stay in character and defer all mechanics to the rules engine.".to_string()
    } else {
        persona
            .narration_rules
            .iter()
            .map(|r| format!("- {r}"))
            .collect::<Vec<_>>()
            .join("\n")
    };

    let mut tone_lines = Vec::new();
    if let Some(cue) = input.dynamic_tone_cue.map(str::trim).filter(|s| !s.is_empty()) {
        tone_lines.push(format!("Dynamic Tone Cue: {cue}"));
    } else {
        tone_lines.push("Dynamic Tone Cue: Match the current scene mood and stakes.".to_string());
    }
    if input.graphics_modular {
        tone_lines.push("Graphics Mode: Modular (set image_prompt to null and omit <scene_prompt>).".to_string());
    } else {
        tone_lines.push(
            "Graphics Mode: Hybrid AI Art (when the location or atmosphere shifts, emit a compact <scene_prompt>wide-angle atmospheric environment description, no characters, painterly dark fantasy</scene_prompt> tag right before ---STATE_JSON---, or set image_prompt in JSON)."
                .to_string(),
        );
    }
    let dynamic_tone_cue = tone_lines.join("\n");

    let continuity_seed = match input.continuity_chronicle {
        Some(chronicle) => {
            let seed_json = serde_json::to_string(&chronicle.continuity_seed_json)
                .map_err(|e| LlmError::PromptError(e.to_string()))?;
            format!(
                "Prior Campaign '{}' (Difficulty: {}, {} turns): {}",
                chronicle.campaign_title,
                enum_snake_case(&chronicle.difficulty)?,
                chronicle.total_turns,
                seed_json
            )
        }
        None => "None (fresh campaign timeline).".to_string(),
    };

    let rolling_summary = if input.memory.warm_summaries.is_empty() {
        "None yet (campaign in opening chapters).".to_string()
    } else {
        input
            .memory
            .warm_summaries
            .iter()
            .map(|s| format!("[Turns {}-{}] {}", s.from_turn, s.to_turn, s.summary_text))
            .collect::<Vec<_>>()
            .join("\n")
    };

    let relevant_codex = format_codex_and_pool(input.memory, input.encounter_pool);

    let (game_mode_str, combat_snapshot) = match &input.campaign.mode {
        GameMode::Exploration => ("exploration".to_string(), "Not in combat.".to_string()),
        GameMode::Combat(combat) => (
            format!("combat (round {})", combat.round),
            format_combat_snapshot(combat),
        ),
    };

    let active_chars = select_party_view(input.campaign, input.active_character_id);
    let character_snapshot = format_character_snapshot(&active_chars);
    let active_conditions = format_active_conditions(&active_chars);
    let inventory_snapshot = format_inventory_snapshot(&active_chars);

    let current_scene_json = serde_json::to_string(&input.campaign.current_scene)
        .map_err(|e| LlmError::PromptError(e.to_string()))?;

    let last_engine_events = if input.last_engine_events.is_empty() {
        "None.".to_string()
    } else {
        input
            .last_engine_events
            .iter()
            .map(|ev| format!("- {ev}"))
            .collect::<Vec<_>>()
            .join("\n")
    };

    let recent_turns = format_recent_turns(input.memory);

    let allowed_biomes = Biome::prompt_enum_list();
    let persona_humor = persona.humor.to_string();

    // Substitute Layers 1-5 placeholders EXCEPT {{PLAYER_INPUT}} first so we can verify
    // no template placeholders were missed without false positives from literal player text.
    let mut rendered = template_body().to_string();
    let replacements: [(&str, &str); 22] = [
        ("{{ALLOWED_BIOMES}}", allowed_biomes.as_str()),
        ("{{PERSONA_NAME}}", persona.name.as_str()),
        ("{{PERSONA_STYLE_PROMPT}}", persona.style_prompt.as_str()),
        ("{{PERSONA_VERBOSITY}}", verbosity.as_str()),
        ("{{PERSONA_LETHALITY}}", lethality.as_str()),
        ("{{PERSONA_HUMOR}}", persona_humor.as_str()),
        ("{{PERSONA_PACING}}", pacing.as_str()),
        ("{{PERSONA_NARRATION_RULES}}", narration_rules.as_str()),
        ("{{DIFFICULTY_TIER}}", difficulty_tier.as_str()),
        ("{{DIFFICULTY_FRAMING_NOTE}}", diff_profile.framing_note),
        ("{{DYNAMIC_TONE_CUE}}", dynamic_tone_cue.as_str()),
        ("{{CONTINUITY_SEED}}", continuity_seed.as_str()),
        ("{{ROLLING_SUMMARY}}", rolling_summary.as_str()),
        ("{{RELEVANT_CODEX}}", relevant_codex.as_str()),
        ("{{GAME_MODE}}", game_mode_str.as_str()),
        ("{{COMBAT_SNAPSHOT}}", combat_snapshot.as_str()),
        ("{{CHARACTER_SNAPSHOT}}", character_snapshot.as_str()),
        ("{{ACTIVE_CONDITIONS}}", active_conditions.as_str()),
        ("{{INVENTORY_SNAPSHOT}}", inventory_snapshot.as_str()),
        ("{{CURRENT_SCENE_JSON}}", current_scene_json.as_str()),
        ("{{LAST_ENGINE_EVENTS}}", last_engine_events.as_str()),
        ("{{RECENT_TURNS}}", recent_turns.as_str()),
    ];

    for (placeholder, value) in replacements {
        rendered = rendered.replace(placeholder, value);
    }

    // Verify all system/context placeholders resolved cleanly before inserting player input.
    let check_without_player = rendered.replace("{{PLAYER_INPUT}}", "");
    if let Some(idx) = check_without_player.find("{{") {
        let snippet: String = check_without_player[idx..].chars().take(40).collect();
        return Err(LlmError::PromptError(format!(
            "unresolved template placeholder near: {snippet}"
        )));
    }

    let sanitized_input = sanitize_player_intent(input.player_input);
    rendered = rendered.replace("{{PLAYER_INPUT}}", &sanitized_input);

    Ok(rendered)
}

/// Splits the 5-layer prompt into role-separated chat messages:
/// - `system`: Layers 1–4 (immutable contract, persona/difficulty, memory/codex, verified state)
/// - `user`: Layer 5 (recent verbatim turns + untrusted `<player_intent>`)
pub fn build_turn_messages(input: &TurnPromptInput<'_>) -> Result<Vec<ChatMessage>, LlmError> {
    let full = build_turn_prompt(input)?;
    let split_idx = full.find(LAYER_5_MARKER).ok_or_else(|| {
        LlmError::PromptError("system_turn_template.md is missing LAYER 5 marker".to_string())
    })?;

    let system_part = full[..split_idx].trim_end().to_string();
    let user_part = full[split_idx..].trim_start().to_string();

    Ok(vec![
        ChatMessage::system(system_part),
        ChatMessage::user(user_part),
    ])
}

/// Builds a strict, minimal retry-once JSON repair request when the initial streamed
/// turn omitted `---STATE_JSON---` or produced invalid Part 2 JSON.
pub fn build_json_repair_messages(
    narrative: &str,
    malformed_json: Option<&str>,
    parse_error: &str,
    current_scene_json: &str,
    graphics_modular: bool,
) -> Vec<ChatMessage> {
    let allowed_biomes = Biome::prompt_enum_list();
    let image_rule = if graphics_modular {
        "\"image_prompt\" MUST be null (Graphics Mode = Modular)."
    } else {
        "\"image_prompt\" may be a concise scene description string or null."
    };

    let system = format!(
        "You repair Part 2 JSON state payloads for a D&D 5e tabletop RPG engine.\n\
         Return ONLY one valid JSON object matching the schema below. Output NO prose, NO markdown fences, NO extra text.\n\
         NEVER invent or mutate HP, AC, gold, inventory, dice outcomes, or conditions directly.\n\
         ALLOWED ENUMS (exact snake_case):\n\
         - biome: {allowed_biomes}\n\
         - time_of_day: dawn | day | sunset | night\n\
         - weather: clear | fog | rain | storm | snow | embers | dust\n\
         - lighting: daylight | torchlight_flicker | moonlight | arcane_glow | pitch_dark\n\
         - mood: calm | mysterious | tense | combat | triumphant | grim\n\
         - audio_cue: none | dice_clatter | sword_clash | spell_cast | door_creak | tavern_cheer | level_up | danger_sting\n\
         - codex_updates[].kind: npc | location | quest\n\
         - tool_calls[].tool (use [] when no mechanical engine action is needed): roll_skill_check | roll_saving_throw | roll_attack | apply_damage | apply_healing | add_condition | remove_condition | start_combat | advance_combat_turn | end_combat | award_xp | change_gold | update_quest | set_world_flag\n\
         SCHEMA:\n\
         {{\"scene\":{{\"biome\":\"string\",\"time_of_day\":\"string\",\"weather\":\"string\",\"lighting\":\"string\",\"mood\":\"string\"}},\"pending_roll\":null|{{\"stat\":\"string\",\"dc\":10,\"reason\":\"string\"}},\"quick_actions\":[\"2 to 4 short labels\"],\"tool_calls\":[{{\"tool\":\"string\",\"args\":{{}}}}],\"codex_updates\":[{{\"kind\":\"npc|location|quest\",\"name\":\"string\",\"note\":\"string\"}}],\"audio_cue\":\"none\",\"image_prompt\":null}}\n\
         {image_rule}"
    );

    let broken_section = match malformed_json {
        Some(raw) => format!("Malformed JSON emitted previously:\n{raw}"),
        None => "The previous response omitted the ---STATE_JSON--- block entirely.".to_string(),
    };

    let user = format!(
        "Current authoritative scene JSON (use as defaults if unchanged):\n{current_scene_json}\n\n\
         Validation error:\n{parse_error}\n\n\
         {broken_section}\n\n\
         Already-streamed narrative prose (derive scene, quick_actions, audio_cue, codex_updates, pending_roll, tool_calls from this):\n\
         {narrative}"
    );

    vec![ChatMessage::system(system), ChatMessage::user(user)]
}

/// Builds a lightweight prose-only rescue request when a small on-device model skipped
/// PART 1 narration and jumped straight to `---STATE_JSON---`.
pub fn build_narrative_rescue_messages(
    input: &TurnPromptInput<'_>,
    raw_state_json: Option<&str>,
) -> Vec<ChatMessage> {
    let persona = &input.campaign.persona;
    let sanitized_input = sanitize_player_intent(input.player_input);
    let active_party = select_party_view(input.campaign, input.active_character_id);
    let hero_name = active_party
        .first()
        .map(|pc| pc.name.as_str())
        .unwrap_or("the adventurer");
    let recent_turns = format_recent_turns(input.memory);
    let state_hint = raw_state_json
        .map(|j| format!("\nScene/state hints: {j}"))
        .unwrap_or_default();

    let system = format!(
        "You are {}, the Dungeon Master narrator for a D&D 5e tabletop RPG ({}).\n\
         Write 2 to 4 vivid sentences of in-character story narration responding to the player's attempt.\n\
         Output ONLY story prose. NEVER output JSON, code fences, `---STATE_JSON---`, tool calls, or `=== LAYER` headers.",
        persona.name, persona.style_prompt
    );

    let user = format!(
        "Active character: {hero_name}\n\
         Current scene: {:?} ({:?}, {:?}, {:?})\n\
         Recent turns:\n{recent_turns}{state_hint}\n\n\
         Player attempt:\n{sanitized_input}\n\n\
         Narrate what happens now in 2-4 sentences of pure story prose:",
        input.campaign.current_scene.biome,
        input.campaign.current_scene.time_of_day,
        input.campaign.current_scene.lighting,
        input.campaign.current_scene.mood,
    );

    vec![ChatMessage::system(system), ChatMessage::user(user)]
}

fn enum_snake_case<T: serde::Serialize>(value: &T) -> Result<String, LlmError> {
    let serialized =
        serde_json::to_value(value).map_err(|e| LlmError::PromptError(e.to_string()))?;
    serialized
        .as_str()
        .map(ToString::to_string)
        .ok_or_else(|| LlmError::PromptError("expected string enum serialization".to_string()))
}

fn select_party_view<'a>(
    campaign: &'a CampaignState,
    active_character_id: Option<&str>,
) -> Vec<&'a CharacterSheet> {
    if let Some(id) = active_character_id {
        if let Some(found) = campaign.find_character(id) {
            let mut ordered = vec![found];
            for member in &campaign.party {
                if member.id != found.id {
                    ordered.push(member);
                }
            }
            return ordered;
        }
    }
    campaign.party.iter().collect()
}

fn format_codex_and_pool(memory: &TieredMemoryView, encounter_pool: &[CustomEntity]) -> String {
    let mut lines = Vec::new();
    for entry in &memory.cold_codex {
        let tags = if entry.tags.is_empty() {
            String::new()
        } else {
            format!(" [tags: {}]", entry.tags.join(", "))
        };
        lines.push(format!(
            "- [{} | {}] {}: {}{}",
            entry.category.as_str(),
            entry.status,
            entry.name,
            entry.summary,
            tags
        ));
    }

    for entity in encounter_pool.iter().filter(|e| e.enabled_for_encounters) {
        let cr = serde_json::to_value(entity.cr)
            .ok()
            .and_then(|v| v.as_str().map(ToString::to_string))
            .unwrap_or_else(|| format!("{:?}", entity.cr));
        lines.push(format!(
            "- [encounter_pool | {} | {}] {} (AC {}, HP {}, +{} atk): {}",
            entity.kind.as_str(),
            cr,
            entity.name,
            entity.ac,
            entity.max_hp,
            entity.attack_bonus,
            entity.lore
        ));
    }

    if lines.is_empty() {
        "None recorded yet.".to_string()
    } else {
        lines.join("\n")
    }
}

fn format_combat_snapshot(combat: &CombatState) -> String {
    let mut lines = Vec::with_capacity(combat.combatants.len() + 1);
    lines.push(format!("Round {} Initiative Order:", combat.round));
    for (idx, c) in combat.combatants.iter().enumerate() {
        let marker = if idx == combat.turn_index {
            "-> [ACTIVE]"
        } else {
            "  "
        };
        let conds = if c.conditions.is_empty() {
            "none".to_string()
        } else {
            c.conditions
                .iter()
                .map(|cond| format!("{cond:?}"))
                .collect::<Vec<_>>()
                .join(", ")
        };
        lines.push(format!(
            "{marker} {} ({:?}) Init {} | HP {}/{} (+{} tmp) | AC {} | Economy: A={}, BA={}, R={}, Move={}ft | Conditions: {}",
            c.name,
            c.kind,
            c.initiative,
            c.current_hp,
            c.max_hp,
            c.temp_hp,
            c.ac,
            c.economy.action_available,
            c.economy.bonus_action_available,
            c.economy.reaction_available,
            c.economy.movement_remaining_ft,
            conds
        ));
    }
    lines.join("\n")
}

fn format_character_snapshot(party: &[&CharacterSheet]) -> String {
    if party.is_empty() {
        return "No active party members.".to_string();
    }

    party
        .iter()
        .map(|pc| {
            let sub = pc
                .subclass
                .map(|s| format!(" ({s:?})"))
                .unwrap_or_default();
            let slots = if pc.spell_slots.has_any_slots() {
                format!(
                    " | Spell Slots: L1 {}/{}, L2 {}/{}, L3 {}/{}",
                    pc.spell_slots.current[0],
                    pc.spell_slots.max[0],
                    pc.spell_slots.current[1],
                    pc.spell_slots.max[1],
                    pc.spell_slots.current[2],
                    pc.spell_slots.max[2]
                )
            } else {
                String::new()
            };
            format!(
                "{} — L{} {:?} {:?}{} | HP {}/{} (+{} tmp) | AC {} | Speed {}ft | Gold {}gp | XP {} | Hit Dice {}/{} | Prof +{}{}",
                pc.name,
                pc.level,
                pc.species,
                pc.class,
                sub,
                pc.current_hp,
                pc.max_hp,
                pc.temp_hp,
                pc.armor_class(),
                pc.speed_ft,
                pc.gold,
                pc.xp,
                pc.hit_dice_remaining,
                pc.hit_dice_total,
                pc.proficiency_bonus(),
                slots
            )
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn format_active_conditions(party: &[&CharacterSheet]) -> String {
    let mut lines = Vec::new();
    for pc in party {
        if !pc.conditions.is_empty() {
            let conds = pc
                .conditions
                .iter()
                .map(|c| format!("{c:?}"))
                .collect::<Vec<_>>()
                .join(", ");
            lines.push(format!("{}: {}", pc.name, conds));
        }
    }
    if lines.is_empty() {
        "None".to_string()
    } else {
        lines.join(" | ")
    }
}

fn format_inventory_snapshot(party: &[&CharacterSheet]) -> String {
    if party.is_empty() {
        return "Empty".to_string();
    }

    party
        .iter()
        .map(|pc| {
            let equipped_ids = [
                pc.equipped_weapon_id.as_deref(),
                pc.equipped_armor_id.as_deref(),
                pc.equipped_shield_id.as_deref(),
            ];
            let items = if pc.inventory.is_empty() {
                "none".to_string()
            } else {
                pc.inventory
                    .iter()
                    .map(|item| {
                        let eq = equipped_ids.contains(&Some(item.id.as_str()));
                        if eq {
                            format!("{} [equipped]", item.name)
                        } else {
                            item.name.clone()
                        }
                    })
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            format!("{}: {}", pc.name, items)
        })
        .collect::<Vec<_>>()
        .join(" | ")
}

fn format_recent_turns(memory: &TieredMemoryView) -> String {
    if memory.hot_events.is_empty() {
        return "Opening turn (no prior turns yet).".to_string();
    }

    memory
        .hot_events
        .iter()
        .map(|ev| match &ev.narrative_text {
            Some(narr) if !narr.trim().is_empty() => {
                format!("[Turn {} | {}] {} — {}", ev.turn_index, ev.event_type, ev.summary, narr)
            }
            _ => format!("[Turn {} | {}] {}", ev.turn_index, ev.event_type, ev.summary),
        })
        .collect::<Vec<_>>()
        .join("\n")
}

// Strict 1:1 TypeScript mirrors of rpg-core, rpg-llm, and src-tauri IPC DTOs.

export type Difficulty = 'story' | 'adventurer' | 'heroic' | 'ironman';

export type Ability =
  | 'strength'
  | 'dexterity'
  | 'constitution'
  | 'intelligence'
  | 'wisdom'
  | 'charisma';

export interface AbilityScores {
  strength: number;
  dexterity: number;
  constitution: number;
  intelligence: number;
  wisdom: number;
  charisma: number;
}

export type AbilityMethod = 'standard_array' | 'point_buy' | 'roll4d6_drop_lowest';

export type Skill =
  | 'acrobatics'
  | 'animal_handling'
  | 'arcana'
  | 'athletics'
  | 'deception'
  | 'history'
  | 'insight'
  | 'intimidation'
  | 'investigation'
  | 'medicine'
  | 'nature'
  | 'perception'
  | 'performance'
  | 'persuasion'
  | 'religion'
  | 'sleight_of_hand'
  | 'stealth'
  | 'survival';

export type Species =
  | 'human'
  | 'elf'
  | 'dwarf'
  | 'halfling'
  | 'dragonborn'
  | 'gnome'
  | 'half_elf'
  | 'half_orc'
  | 'tiefling';

export type Class =
  | 'barbarian'
  | 'bard'
  | 'cleric'
  | 'druid'
  | 'fighter'
  | 'monk'
  | 'paladin'
  | 'ranger'
  | 'rogue'
  | 'sorcerer'
  | 'warlock'
  | 'wizard';

export type Subclass =
  | 'berserker'
  | 'college_of_lore'
  | 'life_domain'
  | 'circle_of_the_land'
  | 'champion'
  | 'way_of_the_open_hand'
  | 'oath_of_devotion'
  | 'hunter'
  | 'thief'
  | 'draconic_bloodline'
  | 'the_fiend'
  | 'school_of_evocation';

export type Condition =
  | 'prone'
  | 'poisoned'
  | 'stunned'
  | 'concentrating'
  | 'unconscious';

export type Die = 'd4' | 'd6' | 'd8' | 'd10' | 'd12' | 'd20' | 'd100';
export type RollMode = 'normal' | 'advantage' | 'disadvantage';

export interface DiceExpr {
  count: number;
  die: Die;
  modifier: number;
}

export interface RollOutcome {
  expr: string;
  rolls: number[];
  kept: number[];
  dropped: number[];
  modifier: number;
  total: number;
  is_nat_20: boolean;
  is_nat_1: boolean;
}

export interface RolledAbilitySet {
  scores: [number, number, number, number, number, number];
  breakdowns: [
    [number, number, number, number],
    [number, number, number, number],
    [number, number, number, number],
    [number, number, number, number],
    [number, number, number, number],
    [number, number, number, number],
  ];
}

export type Biome =
  | 'tavern'
  | 'village'
  | 'forest'
  | 'dungeon'
  | 'cavern'
  | 'ruins'
  | 'swamp'
  | 'mountain'
  | 'plains'
  | 'castle'
  | 'crypt'
  | 'coast';

export type TimeOfDay = 'dawn' | 'day' | 'sunset' | 'night';
export type Weather = 'clear' | 'fog' | 'rain' | 'storm' | 'snow' | 'embers' | 'dust';
export type Lighting =
  | 'daylight'
  | 'torchlight_flicker'
  | 'moonlight'
  | 'arcane_glow'
  | 'pitch_dark';
export type Mood = 'calm' | 'mysterious' | 'tense' | 'combat' | 'triumphant' | 'grim';
export type AudioCue =
  | 'none'
  | 'dice_clatter'
  | 'sword_clash'
  | 'spell_cast'
  | 'door_creak'
  | 'tavern_cheer'
  | 'level_up'
  | 'danger_sting';

export interface SceneDescriptor {
  biome: Biome;
  time_of_day: TimeOfDay;
  weather: Weather;
  lighting: Lighting;
  mood: Mood;
}

export type ItemRarity = 'common' | 'uncommon' | 'rare' | 'very_rare' | 'legendary';
export type ElementalAffinity =
  | 'none'
  | 'fire'
  | 'frost'
  | 'lightning'
  | 'necrotic'
  | 'radiant'
  | 'poison'
  | 'arcane';
export type MaterialFinish =
  | 'iron'
  | 'steel'
  | 'silver'
  | 'obsidian'
  | 'mithral'
  | 'gold'
  | 'bone'
  | 'wood'
  | 'leather';
export type WeaponCategory =
  | 'simple_melee'
  | 'simple_ranged'
  | 'martial_melee'
  | 'martial_ranged';
export type BladeStyle =
  | 'straight'
  | 'curved'
  | 'greataxe'
  | 'warhammer'
  | 'dagger'
  | 'spear'
  | 'bow'
  | 'staff';
export type GuardStyle = 'simple_cross' | 'ornate' | 'ring' | 'basket' | 'none';
export type HiltStyle =
  | 'leather_wrapped'
  | 'wire_bound'
  | 'bone_grip'
  | 'runed_wood'
  | 'gilded';
export type ArmorCategory = 'light' | 'medium' | 'heavy' | 'shield';
export type ArmorTrim = 'plain' | 'studded' | 'plate_fluted' | 'runic' | 'spiked' | 'cloaked';

export interface ItemVisualSpec {
  rarity: ItemRarity;
  material: MaterialFinish;
  elemental: ElementalAffinity;
  blade: BladeStyle | null;
  guard: GuardStyle | null;
  hilt: HiltStyle | null;
  armor_trim: ArmorTrim | null;
}

export type ItemKind =
  | {
      type: 'weapon';
      category: WeaponCategory;
      damage: DiceExpr;
      finesse: boolean;
      ranged: boolean;
      versatile_damage: DiceExpr | null;
      magic_bonus: number;
    }
  | {
      type: 'armor';
      category: ArmorCategory;
      base_ac: number;
      stealth_disadvantage: boolean;
      min_strength: number | null;
      magic_bonus: number;
    }
  | {
      type: 'consumable';
      heal_dice: DiceExpr | null;
      charges: number;
    }
  | {
      type: 'gear';
    };

export interface Item {
  id: string;
  name: string;
  weight_lb: number;
  value_gp: number;
  kind: ItemKind;
  visual: ItemVisualSpec;
}

export interface SpellSlots {
  max: [number, number, number];
  current: [number, number, number];
}

export interface DeathSaves {
  successes: number;
  failures: number;
}

export interface CharacterSheet {
  id: string;
  name: string;
  species: Species;
  class: Class;
  subclass: Subclass | null;
  background: string;
  level: number;
  xp: number;
  ability_method: AbilityMethod;
  abilities: AbilityScores;
  skill_proficiencies: Skill[];
  save_proficiencies: Ability[];
  max_hp: number;
  current_hp: number;
  temp_hp: number;
  hit_dice_total: number;
  hit_dice_remaining: number;
  speed_ft: number;
  spell_slots: SpellSlots;
  death_saves: DeathSaves;
  conditions: Condition[];
  gold: number;
  equipped_weapon_id: string | null;
  equipped_armor_id: string | null;
  equipped_shield_id: string | null;
  inventory: Item[];
}

export type Verbosity = 'concise' | 'balanced' | 'detailed';
export type Lethality = 'forgiving' | 'balanced' | 'brutal';
export type Pacing = 'plot_driven' | 'reactive' | 'sandbox';

export interface DmPersona {
  id: string;
  name: string;
  style_prompt: string;
  verbosity: Verbosity;
  lethality: Lethality;
  humor: number;
  pacing: Pacing;
  narration_rules: string[];
}

export interface PersonaSliders {
  verbosity?: Verbosity | null;
  lethality?: Lethality | null;
  humor?: number | null;
  pacing?: Pacing | null;
}

export type ChallengeRating =
  | 'cr0'
  | 'cr1_8'
  | 'cr1_4'
  | 'cr1_2'
  | 'cr1'
  | 'cr2'
  | 'cr3'
  | 'cr4'
  | 'cr5'
  | 'cr6'
  | 'cr7'
  | 'cr8'
  | 'cr9'
  | 'cr10';

export type CombatantKind = 'player' | 'ally' | 'enemy';

export interface ActionEconomy {
  action_available: boolean;
  bonus_action_available: boolean;
  reaction_available: boolean;
  movement_remaining_ft: number;
}

export interface Combatant {
  id: string;
  name: string;
  kind: CombatantKind;
  initiative: number;
  dex_score: number;
  max_hp: number;
  current_hp: number;
  temp_hp: number;
  ac: number;
  speed_ft: number;
  conditions: Condition[];
  economy: ActionEconomy;
  death_saves: DeathSaves;
  is_dead: boolean;
  cr: ChallengeRating | null;
}

export interface CombatState {
  round: number;
  turn_index: number;
  combatants: Combatant[];
}

export type GameMode =
  | { mode: 'exploration' }
  | ({ mode: 'combat' } & CombatState);

export interface CampaignRecord {
  id: string;
  title: string;
  difficulty: Difficulty;
  persona: DmPersona;
  rng_seed: number;
  current_turn: number;
  archived: boolean;
  created_at: number;
  updated_at: number;
}

export interface CampaignState {
  campaign_id: string;
  title: string;
  difficulty: Difficulty;
  persona: DmPersona;
  rng_seed: number;
  turn_index: number;
  last_active_seq: number;
  party: CharacterSheet[];
  mode: GameMode;
  current_scene: SceneDescriptor;
  last_audio_cue: AudioCue;
  last_quick_actions: string[];
  active_quests: string[];
  completed_quests: string[];
  world_flags: Record<string, unknown>;
  permadeath_triggered: boolean;
}

export type RestKind =
  | { kind: 'short_rest'; hit_dice_to_spend: number }
  | { kind: 'long_rest' };

export interface RestReport {
  kind: RestKind;
  hp_restored: number;
  hit_dice_spent: number;
  hit_dice_recovered: number;
  spell_slots_restored: boolean;
  conditions_cleared: Condition[];
}

export type HpGainMode = 'fixed_average' | 'rolled';

export type AbilityImprovement =
  | { mode: 'single_plus_two'; ability: Ability }
  | { mode: 'split_plus_one'; first: Ability; second: Ability };

export interface LevelUpSpec {
  hp_mode: HpGainMode;
  subclass: Subclass | null;
  asi: AbilityImprovement | null;
  milestone_override: boolean;
}

export interface LevelUpReport {
  old_level: number;
  new_level: number;
  hp_gained: number;
  new_max_hp: number;
  new_proficiency_bonus: number;
  subclass_selected: Subclass | null;
  asi_applied: AbilityImprovement | null;
}

export type GameEventPayload =
  | {
      type: 'campaign_created';
      title: string;
      difficulty: Difficulty;
      persona: DmPersona;
      rng_seed: number;
      initial_party: CharacterSheet[];
      initial_scene: SceneDescriptor;
    }
  | {
      type: 'turn_narrative';
      player_intent: string;
      narrative: string;
      scene: SceneDescriptor;
      audio_cue: AudioCue;
      quick_actions: string[];
    }
  | {
      type: 'dice_rolled';
      actor_id: string;
      label: string;
      outcome: RollOutcome;
    }
  | {
      type: 'combat_started';
      combatants: Combatant[];
    }
  | { type: 'combat_turn_advanced' }
  | { type: 'damage_applied'; target_id: string; amount: number }
  | { type: 'healing_applied'; target_id: string; amount: number }
  | { type: 'condition_changed'; target_id: string; condition: Condition; added: boolean }
  | { type: 'combat_ended' }
  | { type: 'item_transferred'; character_id: string; item: Item; added: boolean }
  | { type: 'gold_changed'; character_id: string; delta: number }
  | { type: 'xp_awarded'; character_id: string; amount: number }
  | {
      type: 'rest_taken';
      character_id: string;
      kind: RestKind;
      hp_restored: number;
      hit_dice_spent: number;
      hit_dice_recovered: number;
      spell_slots_restored: boolean;
      conditions_cleared: Condition[];
    }
  | {
      type: 'character_leveled_up';
      character_id: string;
      new_level: number;
      hp_gained: number;
      subclass: Subclass | null;
      asi: AbilityImprovement | null;
    }
  | { type: 'world_flag_set'; key: string; value: unknown }
  | { type: 'quest_updated'; quest: string; completed: boolean }
  | { type: 'party_member_joined'; character: CharacterSheet }
  | {
      type: 'turn_rewound';
      reverted_turn_index: number;
      restored_to_seq: number;
      restored_turn_index: number;
    };

export interface GameEvent {
  id: number;
  campaign_id: string;
  seq: number;
  turn_index: number;
  timestamp_epoch_s: number;
  event_type: string;
  payload: GameEventPayload;
  narrative_text: string | null;
}

export type CodexCategory =
  | 'npc'
  | 'location'
  | 'faction'
  | 'quest'
  | 'lore'
  | 'item'
  | 'monster';

export interface CodexEntry {
  id: string;
  campaign_id: string;
  category: CodexCategory;
  name: string;
  summary: string;
  tags: string[];
  status: string;
  first_seen_turn: number;
  last_updated_turn: number;
  metadata: Record<string, unknown>;
}

export interface RollingSummary {
  id: string;
  campaign_id: string;
  from_turn: number;
  to_turn: number;
  summary_text: string;
  token_estimate: number;
  created_at: number;
}

export interface HotTurnEntry {
  seq: number;
  turn_index: number;
  event_type: string;
  summary: string;
  narrative_text: string | null;
}

export interface TieredMemoryView {
  hot_window_turns: number;
  hot_events: HotTurnEntry[];
  warm_summaries: RollingSummary[];
  cold_codex: CodexEntry[];
  estimated_tokens: number;
}

export interface PricingRates {
  input_usd_per_million: number;
  output_usd_per_million: number;
}

export interface UsageStats {
  prompt_tokens: number;
  completion_tokens: number;
  total_tokens: number;
  estimated_cost_usd: number | null;
  usage_estimated: boolean;
}

export type LlmProviderKind =
  | 'open_ai_compatible'
  | 'ollama'
  | 'local_llama_cpp'
  | 'mobile_npu';

export type LocalAcceleratorPreference = 'auto' | 'npu' | 'gpu' | 'cpu';

export type RuntimeDeviceKind =
  | 'npu'
  | 'gpu'
  | 'integrated_gpu'
  | 'accelerator'
  | 'cpu'
  | 'unknown';

export interface RuntimeBackendDevice {
  index: number;
  name: string;
  description: string;
  backend: string;
  device_kind: RuntimeDeviceKind;
  memory_total_mb: number;
  memory_free_mb: number;
}

export interface ActiveLocalBackendStatus {
  model_name: string;
  device_index: number | null;
  device_name: string;
  backend: string;
  device_kind: RuntimeDeviceKind;
  offloaded_layers: number;
  is_using_npu: boolean;
  is_using_gpu: boolean;
  fallback_reason: string | null;
}

export interface LocalRuntimeProbe {
  local_llama_compiled: boolean;
  compiled_backends: string[];
  supports_gpu_offload: boolean;
  npu_available: boolean;
  gpu_available: boolean;
  devices: RuntimeBackendDevice[];
  recommended_device_name: string | null;
  recommended_backend: string;
  active_backend: ActiveLocalBackendStatus | null;
  diagnostic_note: string;
}

export type ImageProviderKind =
  | 'disabled'
  | 'comfy_ui'
  | 'automatic1111_forge'
  | 'open_ai_compatible'
  | 'local_on_device';

export interface ImageArtSettings {
  enabled: boolean;
  provider_kind: ImageProviderKind;
  profile_id: string;
  base_url: string;
  model: string;
  width: number;
  height: number;
  steps: number;
  cfg_scale: number;
  timeout_secs: number;
  negative_prompt: string;
  auto_generate_on_turn: boolean;
  local_model_path: string | null;
  local_taesd_path: string | null;
  vae_tiling: boolean;
  evict_llm_before_generation: boolean;
}

export interface AudioSettings {
  muted: boolean;
  master_volume: number;
  ambience_volume: number;
  sfx_volume: number;
  dice_3d_enabled: boolean;
}

export interface MultiplayerSettings {
  display_name: string;
  max_party_size: number;
  enable_lan_mdns: boolean;
  enable_nostr_signaling: boolean;
  nostr_relays: string[];
  relay_url: string;
  auto_sync_scene_art: boolean;
}

export interface AppSettings {
  provider_kind: LlmProviderKind;
  profile_id: string;
  base_url: string;
  model: string;
  timeout_secs: number;
  temperature: number;
  max_tokens: number;
  repair_max_tokens: number;
  enable_json_repair: boolean;
  pricing: PricingRates | null;
  graphics_modular: boolean;
  hot_window_turns: number;
  local_model_path: string | null;
  local_accelerator: LocalAcceleratorPreference;
  local_gpu_layers: number | null;
  image_art: ImageArtSettings;
  audio: AudioSettings;
  multiplayer: MultiplayerSettings;
}

export interface PublicSettingsView {
  settings: AppSettings;
  has_api_key: boolean;
  has_image_api_key: boolean;
  secret_store_backend: string;
  db_path: string;
  exports_dir: string;
  models_dir: string;
}

export interface SceneArtRequest {
  scene: SceneDescriptor;
  custom_prompt?: string | null;
  force_regenerate?: boolean;
}

export interface SceneArtResponse {
  prompt_hash: string;
  prompt: string;
  data_url: string;
  from_cache: boolean;
  provider_kind: ImageProviderKind;
  width: number;
  height: number;
  byte_len: number;
}

export interface SceneArtCacheStats {
  entry_count: number;
  total_bytes: number;
}

export interface PendingRoll {
  stat: string;
  dc: number;
  reason: string;
}

export interface LlmToolCall {
  tool: string;
  args: Record<string, unknown>;
}

export interface CodexUpdateProposal {
  kind: 'npc' | 'location' | 'quest';
  name: string;
  note: string;
}

export interface TurnStatePayload {
  scene: SceneDescriptor;
  pending_roll: PendingRoll | null;
  quick_actions: string[];
  tool_calls: LlmToolCall[];
  codex_updates: CodexUpdateProposal[];
  audio_cue: AudioCue;
  image_prompt: string | null;
}

export type TurnParseStatus =
  | { kind: 'parsed' }
  | { kind: 'repaired'; initial_error: string }
  | { kind: 'raw_narrative_fallback'; initial_error: string; repair_error: string };

export interface AdjudicationSummary {
  engine_events: string[];
  rejected_tool_calls: string[];
  committed_event_count: number;
  codex_updated_count: number;
}

export interface CommittedTurnResponse {
  campaign_state: CampaignState;
  turn_index: number;
  narrative: string;
  state_payload: TurnStatePayload;
  parse_status: TurnParseStatus;
  repair_attempted: boolean;
  adjudication: AdjudicationSummary;
  turn_usage: UsageStats;
  session_usage: UsageStats;
}

export type TurnStreamEvent =
  | {
      event: 'started';
      data: { campaign_id: string; turn_index: number; is_regenerate: boolean };
    }
  | { event: 'narrativeDelta'; data: { text: string } }
  | { event: 'status'; data: { phase: string; message: string } }
  | {
      event: 'adjudicated';
      data: { engine_events: string[]; rejected_tool_calls: string[] };
    }
  | { event: 'completed'; data: CommittedTurnResponse }
  | { event: 'cancelled'; data: { partial_narrative: string; usage: UsageStats } }
  | { event: 'error'; data: { code: string; message: string } };

export interface CampaignSnapshotResponse {
  state: CampaignState;
  events: GameEvent[];
  codex: CodexEntry[];
  tiered_memory: TieredMemoryView;
  session_usage: UsageStats;
}

export interface CreateCharacterInput {
  id?: string | null;
  name: string;
  species: Species;
  class: Class;
  background: string;
  ability_method: AbilityMethod;
  abilities: AbilityScores;
  skill_proficiencies: Skill[];
  starting_items: Item[];
  equipped_weapon_id: string | null;
  equipped_armor_id: string | null;
  equipped_shield_id: string | null;
}

export interface CreateCampaignRequest {
  campaign_id?: string | null;
  title: string;
  difficulty: Difficulty;
  persona_id?: string | null;
  persona_sliders?: PersonaSliders | null;
  custom_persona?: DmPersona | null;
  rng_seed?: number | null;
  initial_scene?: SceneDescriptor | null;
  party: CreateCharacterInput[];
}

export interface SubmitTurnRequest {
  campaign_id: string;
  player_input: string;
  active_character_id?: string | null;
  continuity_chronicle_id?: string | null;
  dynamic_tone_cue?: string | null;
}

export interface RegenerateTurnRequest {
  campaign_id: string;
  active_character_id?: string | null;
  continuity_chronicle_id?: string | null;
  dynamic_tone_cue?: string | null;
}

export interface RewindResponse {
  campaign_state: CampaignState;
  reverted_to_turn: number;
}

export interface TakeRestRequest {
  campaign_id: string;
  character_id?: string | null;
  kind: RestKind;
}

export interface TakeRestResponse {
  campaign_state: CampaignState;
  reports: Array<[string, RestReport]>;
}

export interface LevelUpRequest {
  campaign_id: string;
  character_id: string;
  spec: LevelUpSpec;
}

export interface LevelUpResponse {
  campaign_state: CampaignState;
  report: LevelUpReport;
}

export interface ManualDiceRollRequest {
  campaign_id?: string | null;
  actor_id?: string | null;
  label?: string | null;
  expr: string;
  mode?: RollMode | null;
  seed?: number | null;
}

export interface CharacterFlavorRequest {
  species: Species;
  class: Class;
  background: string;
  name_hint?: string | null;
  tone_hint?: string | null;
  campaign_setting?: string | null;
  seed: number;
}

export interface CharacterFlavorSuggestion {
  names: string[];
  backstory: string;
  personality_traits: string[];
  ideal: string;
  bond: string;
  flaw: string;
  appearance_hook: string;
}

export interface CharacterFlavorResult {
  suggestion: CharacterFlavorSuggestion;
  used_offline_fallback: boolean;
  fallback_reason: string | null;
  usage: UsageStats;
}

export type EntityKind = 'monster' | 'npc' | 'boss' | 'companion';

export interface CustomEntity {
  id: string;
  name: string;
  kind: EntityKind;
  cr: ChallengeRating;
  ac: number;
  max_hp: number;
  attack_bonus: number;
  dpr: number;
  save_dc: number;
  traits: string[];
  lore: string;
  biomes: Biome[];
  tags: string[];
  visual_hint: string | null;
  enabled_for_encounters: boolean;
  source_campaign_id: string | null;
  created_at: number;
}

export interface EncounterPoolFilter {
  biome?: Biome | null;
  max_cr?: ChallengeRating | null;
  kind?: EntityKind | null;
  enabled_only: boolean;
}

export interface ClampedEntityStats {
  ac: number;
  max_hp: number;
  attack_bonus: number;
  dpr: number;
  save_dc: number;
  was_clamped: boolean;
  clamped_fields: string[];
}

export type EncounterTier =
  | 'trivial'
  | 'easy'
  | 'medium'
  | 'hard'
  | 'deadly'
  | 'over_budget';

export interface EncounterEvaluation {
  raw_xp: number;
  count_multiplier: number;
  adjusted_xp: number;
  tier: EncounterTier;
  within_budget: boolean;
}

export interface GenerateEntityIpcRequest {
  id?: string | null;
  concept: string;
  kind: EntityKind;
  target_cr: ChallengeRating;
  preferred_biomes: Biome[];
  campaign_id?: string | null;
  enabled_for_encounters: boolean;
  party_levels?: number[] | null;
  difficulty?: Difficulty | null;
  persist: boolean;
}

export interface GeneratedEntityResult {
  entity: CustomEntity;
  clamp_report: ClampedEntityStats;
  encounter_evaluation: EncounterEvaluation | null;
  repair_attempted: boolean;
  usage: UsageStats;
}

export type ChronicleStage =
  | { stage: 'chunking' }
  | {
      stage: 'mapping_chunk';
      chunk_index: number;
      total_chunks: number;
      from_turn: number;
      to_turn: number;
    }
  | { stage: 'reducing'; total_beats: number }
  | { stage: 'completed' };

export interface ChronicleProgress {
  stage: ChronicleStage;
  fraction: number;
  message: string;
}

export interface ChronicleChunkBeats {
  chunk_index: number;
  from_turn: number;
  to_turn: number;
  key_events: string[];
  npc_fates: string[];
  world_changes: string[];
  unresolved_hooks: string[];
  notable_hero_fates: string[];
}

export interface ContinuitySeed {
  era_summary: string;
  major_factions: string[];
  world_changes: string[];
  notable_npcs: string[];
  unresolved_hooks: string[];
  fallen_or_retired_heroes: string[];
}

export interface WorldChronicle {
  id: string;
  campaign_id: string;
  campaign_title: string;
  difficulty: Difficulty;
  total_turns: number;
  epilogue_markdown: string;
  continuity_seed_json: ContinuitySeed | Record<string, unknown>;
  created_at: number;
}

export interface GenerateChronicleIpcRequest {
  campaign_id: string;
  chronicle_id?: string | null;
  config?: {
    chunk_token_budget: number;
    continuity_seed_max_tokens: number;
    map_temperature: number | null;
    reduce_temperature: number | null;
    map_max_tokens: number | null;
    reduce_max_tokens: number | null;
    max_repair_attempts: number;
  } | null;
  persist: boolean;
}

export interface GeneratedChronicleResult {
  chronicle: WorldChronicle;
  continuity_seed: ContinuitySeed;
  continuity_seed_tokens: number;
  seed_was_trimmed: boolean;
  mapped_chunks: ChronicleChunkBeats[];
  usage: UsageStats;
}

export type ChronicleStreamEvent =
  | { event: 'progress'; data: ChronicleProgress }
  | { event: 'completed'; data: GeneratedChronicleResult }
  | { event: 'cancelled'; data: { usage: UsageStats } }
  | { event: 'error'; data: { code: string; message: string } };

export type LegacyOutcome = 'active' | 'retired' | 'fallen' | 'ascended';

export interface CharacterLegacy {
  id: string;
  source_campaign_id: string | null;
  character_name: string;
  species: Species;
  class: Class;
  subclass: Subclass | null;
  final_level: number;
  outcome: LegacyOutcome;
  deeds_summary: string;
  signature_items: Item[];
  sheet_snapshot: CharacterSheet;
  created_at: number;
}

export interface SaveLegacyRequest {
  id?: string | null;
  campaign_id: string;
  character_id: string;
  outcome: LegacyOutcome;
  deeds_summary: string;
  signature_items: Item[];
}

export interface ExportBundleRequest {
  campaign_id: string;
  write_to_exports_dir: boolean;
  output_path?: string | null;
}

export interface ExportBundleResponse {
  campaign_id: string;
  bundle_json: string;
  written_path: string | null;
}

export type ImportStrategyDto =
  | { mode: 'fail_if_exists' }
  | { mode: 'clone_with_new_id'; new_campaign_id: string };

export interface ImportBundleRequest {
  bundle_json?: string | null;
  file_path?: string | null;
  strategy: ImportStrategyDto;
}

export interface ImportBundleResponse {
  imported_campaign_id: string;
  campaign_state: CampaignState;
}

export interface AppErrorPayload {
  code: string;
  message: string;
}

// ============================================================================
// Milestone 5: Hardware Profiler & Resumable On-Device Model Downloader
// ============================================================================

export interface MobileModelSpec {
  id: string;
  rank: number;
  name: string;
  repo: string;
  filename: string;
  download_url: string;
  format: string;
  quantization: string;
  runtime: string;
  approx_size_mb: number;
  min_free_disk_mb: number;
  recommended_ctx: number;
  sha256: string | null;
  verify_from_hf_api: boolean;
  strengths: string;
}

export type ModelInstallStatus =
  | { status: 'not_downloaded' }
  | { status: 'partial'; downloaded_bytes: number; total_bytes: number | null }
  | {
      status: 'installed';
      file_path: string;
      file_size_bytes: number;
      verified_sha256: string | null;
      verified: boolean;
    };

export interface HardwareProfile {
  platform: string;
  arch: string;
  is_mobile: boolean;
  soc_or_cpu: string;
  cpu_cores: number;
  total_ram_mb: number;
  available_ram_mb: number;
  free_disk_mb: number;
  total_disk_mb: number;
  models_dir: string;
  recommended_accelerator: string;
  os_version: string | null;
  low_memory_device: boolean;
  detected_tier_id: string;
  ram_overridden: boolean;
  npu_detected: boolean;
  npu_vendor_or_name: string | null;
  npu_runtime_ready: boolean;
  has_hexagon_rpc: boolean;
  has_hexagon_skels: boolean;
  hexagon_adsp_path_configured: boolean;
  active_inference_backend: string;
  runtime_probe: LocalRuntimeProbe;
}

export interface LocalRuntimeDiagnostics {
  configured_preference: LocalAcceleratorPreference;
  configured_gpu_layers: number | null;
  hardware: HardwareProfile;
  is_npu_hardware_detected: boolean;
  is_npu_runtime_ready: boolean;
  is_using_npu: boolean;
  is_using_gpu: boolean;
  summary: string;
  next_steps: string | null;
}

export interface RecommendedModelEntry {
  spec: MobileModelSpec;
  tier_id: string;
  fits_ram: boolean;
  fits_disk: boolean;
  install_status: ModelInstallStatus;
  is_active_local_model: boolean;
}

export interface EnrichedTierView {
  id: string;
  label: string;
  min_ram_gb: number;
  recommended_ram_budget_pct: number;
  complexity_note: string;
  is_recommended_for_device: boolean;
  models: RecommendedModelEntry[];
}

export interface HardwareRecommendationReport {
  hardware: HardwareProfile;
  catalog_version: number;
  catalog_updated_at: string;
  catalog_notes: string;
  recommended_tier_id: string;
  recommended_tier_label: string;
  complexity_note: string;
  low_ram_warning: string | null;
  recommended_models: RecommendedModelEntry[];
  all_tiers: EnrichedTierView[];
}

export interface DownloadedModelInfo {
  model_id: string;
  filename: string;
  file_path: string;
  file_size_bytes: number;
  sha256: string;
  verified: boolean;
  resumed_from_bytes: number;
}

export type ModelDownloadEvent =
  | {
      event: 'started';
      data: {
        model_id: string;
        filename: string;
        resumed_from_bytes: number;
        total_bytes: number | null;
        expected_sha256: string | null;
      };
    }
  | {
      event: 'progress';
      data: {
        model_id: string;
        downloaded_bytes: number;
        total_bytes: number | null;
        speed_bytes_per_sec: number;
        fraction: number | null;
      };
    }
  | { event: 'verifying'; data: { model_id: string } }
  | { event: 'completed'; data: DownloadedModelInfo }
  | {
      event: 'paused';
      data: { model_id: string; downloaded_bytes: number; total_bytes: number | null };
    }
  | { event: 'error'; data: { model_id: string; code: string; message: string } };

// ============================================================================
// On-Device Stable Diffusion (`stable-diffusion.cpp`) & QNN Art Management
// ============================================================================

export type LocalImageModelKind = 'checkpoint' | 'taesd' | 'bg_remover' | 'qnn_pack';

export interface PackFileSpec {
  filename: string;
  download_url: string;
  sha256?: string | null;
}

export interface LocalImageModelSpec {
  id: string;
  rank: number;
  kind: LocalImageModelKind;
  name: string;
  repo: string;
  filename: string;
  download_url: string;
  format: string;
  quantization: string;
  runtime: string;
  approx_size_mb: number;
  min_free_disk_mb: number;
  min_ram_gb: number;
  recommended_width: number;
  recommended_height: number;
  recommended_steps: number;
  recommended_cfg_scale: number;
  recommended_sampler: string;
  sha256: string | null;
  verify_from_hf_api: boolean;
  strengths: string;
  target_subdir?: string | null;
  pack_files?: PackFileSpec[];
}

export type ArtBackend = 'qnn_htp' | 'sd_cpp_fallback';
export type ArtJobKind = 'scene_backdrop' | 'npc_portrait';

export interface ArtRequest {
  kind: ArtJobKind;
  prompt: string;
  negative_prompt: string;
  width: number;
  height: number;
  steps: number;
  seed?: number | null;
  remove_background: boolean;
}

export interface ArtResult {
  file_path: string;
  backend_used: ArtBackend;
  duration_ms: number;
  cutout_applied: boolean;
}

export interface ArtBackendStatus {
  qnn_htp_ready: boolean;
  detected_soc: string;
  is_flagship_soc: boolean;
  installed_qnn_packs: string[];
  sd_cpp_ready: boolean;
  bg_remover_ready: boolean;
  active_backend: ArtBackend | null;
  auto_scene_allowed: boolean;
  notes: string | null;
}

export interface LocalSdRuntimeStatus {
  available: boolean;
  library_name: string;
  library_path: string | null;
  backend_info: string | null;
  abi_version: number | null;
  hint: string;
}

export interface LocalImageModelEntry {
  spec: LocalImageModelSpec;
  fits_ram: boolean;
  fits_disk: boolean;
  install_status: ModelInstallStatus;
  is_active: boolean;
}

export interface LocalImageModelsReport {
  runtime: LocalSdRuntimeStatus;
  hardware: HardwareProfile;
  catalog_version: number;
  catalog_updated_at: string;
  catalog_notes: string;
  ram_guidance: string;
  models: LocalImageModelEntry[];
}

// ============================================================================
// Milestone 6C/6D: Zero-Relay P2P Multiplayer DTOs & Live Events
// ============================================================================

export type MultiplayerRole = 'offline' | 'host' | 'guest';

export type NatType =
  | { kind: 'open_or_port_mapped' }
  | { kind: 'endpoint_independent_cone' }
  | { kind: 'symmetric_sequential'; delta: number }
  | { kind: 'symmetric_random' }
  | { kind: 'udp_blocked_or_offline' };

export type CandidateKind =
  | 'lan_v4'
  | 'global_v6'
  | 'port_mapped'
  | 'public_v4'
  | 'stun_reflexive';

export interface NetworkCandidate {
  addr: string;
  kind: CandidateKind;
}

export type PortMappingKind = 'upnp_igd' | 'nat_pmp';

export interface NatDiagnosticReport {
  nat_type: NatType;
  local_port: number;
  has_global_ipv6: boolean;
  port_mapping: PortMappingKind | null;
  external_addr: string | null;
  stun_observations: string[];
  candidates: NetworkCandidate[];
  relay_url?: string | null;
  relay_connected?: boolean;
}

export interface OfflineGuestAuthorized {
  guest_peer_id: string;
  guest_display_name: string;
  relay_url: string | null;
}

export interface LanDiscoveredHost {
  instance_name: string;
  host_peer_id: string;
  host_public_key: number[];
  campaign_title: string;
  host_display_name: string;
  difficulty: Difficulty;
  party_count: number;
  max_party_size: number;
  port: number;
  addrs: string[];
  room_code_required: boolean;
  relay_url?: string | null;
  ttl_secs: number;
  last_seen_epoch_s: number;
}

export interface PeerPresence {
  peer_id: string;
  display_name: string;
  character_id: string | null;
  character_name: string | null;
  is_host: boolean;
  connected: boolean;
  ready: boolean;
  ping_ms: number | null;
}

export interface PendingPartyIntent {
  peer_id: string;
  character_id: string;
  character_name: string;
  intent_text: string;
  ready: boolean;
  submitted_at_epoch_s: number;
}

export type TurnInputMode = 'exploration_gather' | 'combat_strict_initiative';

export type SyncKind = 'delta' | 'full_snapshot';

export interface PartyChatMessage {
  message_id: string;
  sender_peer_id: string;
  sender_name: string;
  character_name: string | null;
  text: string;
  in_character: boolean;
  timestamp_epoch_s: number;
}

export interface GuestCampaignSnapshot {
  state: CampaignState;
  active_events: GameEvent[];
  last_synced_seq: number;
}

export interface MultiplayerStatusSnapshot {
  role: MultiplayerRole;
  local_peer_id: string;
  local_public_key_hex: string;
  display_name: string;
  campaign_id: string | null;
  campaign_title: string | null;
  room_code: string | null;
  offline_offer_token: string | null;
  host_peer_id: string | null;
  host_listen_addr: string | null;
  assigned_character_id: string | null;
  turn_input_mode: TurnInputMode;
  active_combatant_id: string | null;
  current_turn_index: number;
  last_synced_seq: number;
  max_party_size: number;
  roster: PeerPresence[];
  pending_intents: PendingPartyIntent[];
  party_chat: PartyChatMessage[];
  nat_report: NatDiagnosticReport | null;
  relay_url: string | null;
  connected_nostr_relays: string[];
  lan_advertising: boolean;
}

export type MultiplayerEvent =
  | { event: 'sessionStarted'; data: { status: MultiplayerStatusSnapshot } }
  | { event: 'sessionClosed'; data: { reason: string } }
  | { event: 'natUpdated'; data: { report: NatDiagnosticReport } }
  | { event: 'rosterUpdated'; data: { roster: PeerPresence[] } }
  | {
      event: 'intentQueueUpdated';
      data: {
        turn_index: number;
        mode: TurnInputMode;
        intents: PendingPartyIntent[];
        active_combatant_id: string | null;
      };
    }
  | { event: 'partyChatReceived'; data: { message: PartyChatMessage } }
  | { event: 'turnStream'; data: TurnStreamEvent }
  | {
      event: 'diceRolled';
      data: {
        turn_index: number;
        actor_id: string;
        label: string;
        outcome: RollOutcome;
      };
    }
  | {
      event: 'campaignStateSynced';
      data: { state: CampaignState; last_seq: number; sync_kind: SyncKind };
    }
  | { event: 'eventAppended'; data: { event: GameEvent; state: CampaignState } }
  | {
      event: 'campaignRewound';
      data: { restored_to_seq: number; restored_turn_index: number; state: CampaignState };
    }
  | { event: 'sceneArtSynced'; data: { art: SceneArtResponse } }
  | {
      event: 'hostOverrideNotice';
      data: { skipped_character_id: string; reason: string };
    }
  | { event: 'actionRejected'; data: { code: string; reason: string } }
  | { event: 'error'; data: { code: string; message: string } };

export interface HostCampaignRequest {
  campaign_id: string;
  display_name?: string | null;
  host_character_id?: string | null;
  max_party_size?: number | null;
  enable_nostr?: boolean | null;
  enable_lan_mdns?: boolean | null;
  enable_nat_discovery?: boolean | null;
}

export interface JoinRoomCodeRequest {
  room_code: string;
  display_name?: string | null;
  character?: CharacterSheet | null;
  existing_character_id?: string | null;
}

export interface OfflineJoinInitRequest {
  offer_token: string;
  display_name?: string | null;
  enable_nat_discovery?: boolean | null;
}

export interface OfflineJoinPendingResponse {
  answer_token: string;
  campaign_title: string;
  host_display_name: string;
  host_peer_id: string;
  nat_report: NatDiagnosticReport;
}

export interface CompleteOfflineJoinRequest {
  character?: CharacterSheet | null;
  existing_character_id?: string | null;
}

export interface DirectJoinRequest {
  host_addr: string;
  host_public_key_hex: string;
  display_name?: string | null;
  character?: CharacterSheet | null;
  existing_character_id?: string | null;
  reconnect_last_seq?: number | null;
}

export interface SubmitPartyIntentRequest {
  intent_text: string;
  character_id?: string | null;
  ready?: boolean | null;
}

export interface TriggerPartyTurnRequest {
  force_unready?: boolean;
  continuity_chronicle_id?: string | null;
  dynamic_tone_cue?: string | null;
  fallback_host_intent?: string | null;
}

export interface HostOverrideCombatRequest {
  skip_turn?: boolean;
  override_intent?: string | null;
  reason?: string | null;
  continuity_chronicle_id?: string | null;
  dynamic_tone_cue?: string | null;
}

export interface HostOverrideCombatResponse {
  skipped_character_id: string;
  campaign_state: CampaignState;
  committed_turn: CommittedTurnResponse | null;
}

export interface SendPartyChatRequest {
  text: string;
  in_character?: boolean;
}

export interface GuestManualRollRequest {
  character_id?: string | null;
  label: string;
  dice_expr: string;
  mode?: RollMode | null;
}

export interface GuestRestRequest {
  character_id?: string | null;
  kind: RestKind;
  hit_dice_to_spend?: number;
}

export interface GuestLevelUpRequest {
  character_id?: string | null;
  spec: LevelUpSpec;
}

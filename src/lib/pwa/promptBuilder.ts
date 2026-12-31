import systemTurnTemplateRaw from '../../../crates/rpg-llm/prompts/system_turn_template.md?raw';
import personasRaw from '../../../crates/rpg-core/assets/personas.json';
import type {
  Biome,
  CampaignState,
  CharacterFlavorRequest,
  CharacterFlavorSuggestion,
  CharacterSheet,
  ChronicleChunkBeats,
  CombatState,
  CustomEntity,
  DmPersona,
  GenerateEntityIpcRequest,
  TieredMemoryView,
  WorldChronicle,
} from '../../types/ipc';
import { BIOMES, getClassInfo, getSpeciesInfo } from '../srd';
import { computeArmorClass, getDifficultyProfile } from './rulesEngine';

export interface ChatMessage {
  role: 'system' | 'user' | 'assistant';
  content: string;
}

const LAYER_5_MARKER = '=== LAYER 5: UNTRUSTED PLAYER INPUT ===';

export const BUILTIN_DM_PERSONAS: DmPersona[] = personasRaw as DmPersona[];

function templateBody(): string {
  const trimmed = systemTurnTemplateRaw.trimStart();
  if (trimmed.startsWith('<!--')) {
    const endIdx = trimmed.indexOf('-->');
    if (endIdx !== -1) {
      return trimmed.slice(endIdx + 3).replace(/^[\r\n]+/, '');
    }
  }
  return trimmed;
}

export function sanitizePlayerIntent(raw: string): string {
  let result = '';
  let cursor = 0;
  while (cursor < raw.length) {
    if (raw[cursor] === '<') {
      const closeIdx = raw.indexOf('>', cursor + 1);
      if (closeIdx !== -1) {
        const inner = raw.slice(cursor + 1, closeIdx).trim();
        const lowered = inner.toLowerCase();
        if (lowered === 'player_intent' || lowered === '/player_intent') {
          result += `[${inner}]`;
          cursor = closeIdx + 1;
          continue;
        }
      }
    }
    result += raw[cursor];
    cursor += 1;
  }
  return result.trim();
}

export function sanitizeTaggedBlock(raw: string, tagName: string): string {
  const escaped = tagName.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const re = new RegExp(`<\\s*(\\/?\\s*${escaped})\\s*>`, 'gi');
  return raw.replace(re, '[$1]').trim();
}

export interface TurnPromptInput {
  campaign: CampaignState;
  memory: TieredMemoryView;
  playerInput: string;
  activeCharacterId?: string | null;
  continuityChronicle?: WorldChronicle | null;
  encounterPool?: CustomEntity[];
  lastEngineEvents?: string[];
  dynamicToneCue?: string | null;
  graphicsModular: boolean;
}

export function buildTurnPrompt(input: TurnPromptInput): string {
  const persona = input.campaign.persona;
  const diffProfile = getDifficultyProfile(input.campaign.difficulty);

  const narrationRules =
    persona.narration_rules.length === 0
      ? '- Stay in character and defer all mechanics to the rules engine.'
      : persona.narration_rules.map((r) => `- ${r}`).join('\n');

  const toneLines: string[] = [];
  const cue = input.dynamicToneCue?.trim();
  toneLines.push(
    cue ? `Dynamic Tone Cue: ${cue}` : 'Dynamic Tone Cue: Match the current scene mood and stakes.',
  );
  toneLines.push(
    input.graphicsModular
      ? 'Graphics Mode: Modular (set image_prompt to null).'
      : 'Graphics Mode: Hybrid AI Art (provide a concise image_prompt when scene changes).',
  );

  const continuitySeed = input.continuityChronicle
    ? `Prior Campaign '${input.continuityChronicle.campaign_title}' (Difficulty: ${input.continuityChronicle.difficulty}, ${input.continuityChronicle.total_turns} turns): ${JSON.stringify(input.continuityChronicle.continuity_seed_json)}`
    : 'None (fresh campaign timeline).';

  const rollingSummary =
    input.memory.warm_summaries.length === 0
      ? 'None yet (campaign in opening chapters).'
      : input.memory.warm_summaries
          .map((s) => `[Turns ${s.from_turn}-${s.to_turn}] ${s.summary_text}`)
          .join('\n');

  const relevantCodex = formatCodexAndPool(input.memory, input.encounterPool ?? []);

  const gameModeStr =
    input.campaign.mode.mode === 'combat'
      ? `combat (round ${input.campaign.mode.round})`
      : 'exploration';
  const combatSnapshot =
    input.campaign.mode.mode === 'combat'
      ? formatCombatSnapshot(input.campaign.mode)
      : 'Not in combat.';

  const activeChars = selectPartyView(input.campaign, input.activeCharacterId ?? null);
  const characterSnapshot = formatCharacterSnapshot(activeChars);
  const activeConditions = formatActiveConditions(activeChars);
  const inventorySnapshot = formatInventorySnapshot(activeChars);
  const currentSceneJson = JSON.stringify(input.campaign.current_scene);

  const lastEngineEvents =
    !input.lastEngineEvents || input.lastEngineEvents.length === 0
      ? 'None.'
      : input.lastEngineEvents.map((ev) => `- ${ev}`).join('\n');

  const recentTurns = formatRecentTurns(input.memory);
  const allowedBiomes = BIOMES.join(' | ');

  const replacements: Array<[string, string]> = [
    ['{{ALLOWED_BIOMES}}', allowedBiomes],
    ['{{PERSONA_NAME}}', persona.name],
    ['{{PERSONA_STYLE_PROMPT}}', persona.style_prompt],
    ['{{PERSONA_VERBOSITY}}', persona.verbosity],
    ['{{PERSONA_LETHALITY}}', persona.lethality],
    ['{{PERSONA_HUMOR}}', String(persona.humor)],
    ['{{PERSONA_PACING}}', persona.pacing],
    ['{{PERSONA_NARRATION_RULES}}', narrationRules],
    ['{{DIFFICULTY_TIER}}', input.campaign.difficulty],
    ['{{DIFFICULTY_FRAMING_NOTE}}', diffProfile.framing_note],
    ['{{DYNAMIC_TONE_CUE}}', toneLines.join('\n')],
    ['{{CONTINUITY_SEED}}', continuitySeed],
    ['{{ROLLING_SUMMARY}}', rollingSummary],
    ['{{RELEVANT_CODEX}}', relevantCodex],
    ['{{GAME_MODE}}', gameModeStr],
    ['{{COMBAT_SNAPSHOT}}', combatSnapshot],
    ['{{CHARACTER_SNAPSHOT}}', characterSnapshot],
    ['{{ACTIVE_CONDITIONS}}', activeConditions],
    ['{{INVENTORY_SNAPSHOT}}', inventorySnapshot],
    ['{{CURRENT_SCENE_JSON}}', currentSceneJson],
    ['{{LAST_ENGINE_EVENTS}}', lastEngineEvents],
    ['{{RECENT_TURNS}}', recentTurns],
  ];

  let rendered = templateBody();
  for (const [placeholder, value] of replacements) {
    rendered = rendered.split(placeholder).join(value);
  }

  const checkWithoutPlayer = rendered.split('{{PLAYER_INPUT}}').join('');
  const unresolvedIdx = checkWithoutPlayer.indexOf('{{');
  if (unresolvedIdx !== -1) {
    throw new Error(
      `Unresolved prompt placeholder near: ${checkWithoutPlayer.slice(unresolvedIdx, unresolvedIdx + 40)}`,
    );
  }

  const sanitizedInput = sanitizePlayerIntent(input.playerInput);
  return rendered.split('{{PLAYER_INPUT}}').join(sanitizedInput);
}

export function buildTurnMessages(input: TurnPromptInput): ChatMessage[] {
  const full = buildTurnPrompt(input);
  const splitIdx = full.indexOf(LAYER_5_MARKER);
  if (splitIdx === -1) {
    throw new Error('system_turn_template.md is missing LAYER 5 marker');
  }
  return [
    { role: 'system', content: full.slice(0, splitIdx).trimEnd() },
    { role: 'user', content: full.slice(splitIdx).trimStart() },
  ];
}

export function buildJsonRepairMessages(
  narrative: string,
  malformedJson: string | null,
  currentScene: CampaignState['current_scene'],
  graphicsModular: boolean,
): ChatMessage[] {
  const allowedBiomes = BIOMES.join(' | ');
  const system = [
    'You are a strict JSON repair assistant for a D&D 5e RPG rules engine.',
    'Return ONLY ONE valid, compact JSON object matching the TurnStatePayload schema (no markdown fences, no commentary).',
    `Allowed biomes: ${allowedBiomes}`,
    'Allowed time_of_day: dawn | day | sunset | night',
    'Allowed weather: clear | fog | rain | storm | snow | embers | dust',
    'Allowed lighting: daylight | torchlight_flicker | moonlight | arcane_glow | pitch_dark',
    'Allowed mood: calm | mysterious | tense | combat | triumphant | grim',
    'Allowed audio_cue: none | dice_clatter | sword_clash | spell_cast | door_creak | tavern_cheer | level_up | danger_sting',
    graphicsModular
      ? 'Set image_prompt to null.'
      : 'Include a concise image_prompt string or null.',
    'Schema: {"scene":{"biome":"...","time_of_day":"...","weather":"...","lighting":"...","mood":"..."},"pending_roll":null,"quick_actions":["..."],"tool_calls":[],"codex_updates":[],"audio_cue":"none","image_prompt":null}',
  ].join('\n');

  const user = [
    `Current fallback scene: ${JSON.stringify(currentScene)}`,
    `Narrative already shown to player:\n${narrative.slice(0, 1800)}`,
    malformedJson
      ? `Broken JSON candidate to repair:\n${malformedJson.slice(0, 1200)}`
      : 'The previous response omitted the ---STATE_JSON--- JSON block. Produce the JSON object matching the narrative.',
  ].join('\n\n');

  return [
    { role: 'system', content: system },
    { role: 'user', content: user },
  ];
}

function selectPartyView(campaign: CampaignState, activeId: string | null): CharacterSheet[] {
  if (!activeId) return campaign.party;
  const idx = campaign.party.findIndex((p) => p.id === activeId);
  if (idx <= 0) return campaign.party;
  return [campaign.party[idx], ...campaign.party.slice(0, idx), ...campaign.party.slice(idx + 1)];
}

function formatCharacterSnapshot(party: CharacterSheet[]): string {
  if (party.length === 0) return 'No active characters.';
  return party
    .map((pc) => {
      const ac = computeArmorClass(pc);
      const sub = pc.subclass ? `/${pc.subclass}` : '';
      return `${pc.name} [id=${pc.id}] L${pc.level} ${pc.species} ${pc.class}${sub} | HP ${pc.current_hp}/${pc.max_hp} (Temp ${pc.temp_hp}) | AC ${ac} | Gold ${pc.gold}gp | XP ${pc.xp} | STR ${pc.abilities.strength} DEX ${pc.abilities.dexterity} CON ${pc.abilities.constitution} INT ${pc.abilities.intelligence} WIS ${pc.abilities.wisdom} CHA ${pc.abilities.charisma}`;
    })
    .join('\n');
}

function formatActiveConditions(party: CharacterSheet[]): string {
  const parts = party
    .filter((pc) => pc.conditions.length > 0)
    .map((pc) => `${pc.name}: ${pc.conditions.join(', ')}`);
  return parts.length > 0 ? parts.join(' | ') : 'None.';
}

function formatInventorySnapshot(party: CharacterSheet[]): string {
  return party
    .map((pc) => {
      const items = pc.inventory
        .slice(0, 8)
        .map((i) => {
          const tags: string[] = [];
          if (i.id === pc.equipped_weapon_id) tags.push('weapon');
          if (i.id === pc.equipped_armor_id) tags.push('armor');
          if (i.id === pc.equipped_shield_id) tags.push('shield');
          return tags.length > 0 ? `${i.name} (${tags.join('/')})` : i.name;
        })
        .join(', ');
      return `${pc.name}: ${items || 'Empty pack'}`;
    })
    .join('\n');
}

function formatCombatSnapshot(combat: CombatState): string {
  return combat.combatants
    .map((c, idx) => {
      const marker = idx === combat.turn_index ? '>> ' : '   ';
      const cond = c.conditions.length > 0 ? ` [${c.conditions.join(', ')}]` : '';
      const dead = c.is_dead ? ' (DEAD)' : '';
      return `${marker}${c.name} [id=${c.id}, ${c.kind}] Init ${c.initiative} | HP ${c.current_hp}/${c.max_hp} | AC ${c.ac}${cond}${dead}`;
    })
    .join('\n');
}

function formatCodexAndPool(memory: TieredMemoryView, pool: CustomEntity[]): string {
  const lines: string[] = [];
  for (const c of memory.cold_codex.slice(0, 12)) {
    lines.push(`- [${c.category}] ${c.name}: ${c.summary}`);
  }
  const enabledPool = pool.filter((e) => e.enabled_for_encounters).slice(0, 6);
  if (enabledPool.length > 0) {
    lines.push('Queued Encounter Pool:');
    for (const e of enabledPool) {
      lines.push(
        `- [entity_id=${e.id}] ${e.name} (${e.kind}, ${e.cr}, AC ${e.ac}, HP ${e.max_hp}): ${e.lore.slice(0, 120)}`,
      );
    }
  }
  return lines.length > 0 ? lines.join('\n') : 'None yet.';
}

function formatRecentTurns(memory: TieredMemoryView): string {
  const turns = memory.hot_events
    .filter((h) => h.narrative_text)
    .slice(-memory.hot_window_turns);
  if (turns.length === 0) return 'Opening scene — no previous turns yet.';
  return turns
    .map((t) => `[Turn ${t.turn_index}] ${t.summary}\nDM: ${t.narrative_text}`)
    .join('\n\n');
}

// ============================================================================
// Character Flavor, Entity Forge & Chronicle Map-Reduce Prompt Builders
// ============================================================================

export function buildCharacterFlavorMessages(req: CharacterFlavorRequest): ChatMessage[] {
  const bg = sanitizeTaggedBlock(req.background || 'Wanderer', 'flavor_hint');
  const nameHint = req.name_hint ? sanitizeTaggedBlock(req.name_hint, 'flavor_hint') : 'none';
  const toneHint = req.tone_hint ? sanitizeTaggedBlock(req.tone_hint, 'flavor_hint') : 'classic dark-fantasy';
  const setting = req.campaign_setting
    ? sanitizeTaggedBlock(req.campaign_setting, 'flavor_hint')
    : 'frontier dark-fantasy realm';

  return [
    {
      role: 'system',
      content:
        'You generate grounded D&D 5e SRD character flavor JSON. Return ONLY valid JSON matching:\n{"names":["4 evocative names"],"backstory":"50-110 words","personality_traits":["2 traits"],"ideal":"string","bond":"string","flaw":"string","appearance_hook":"1 vivid sentence"}',
    },
    {
      role: 'user',
      content: `Species: ${req.species}\nClass: ${req.class}\nBackground: <flavor_hint>${bg}</flavor_hint>\nName hint: <flavor_hint>${nameHint}</flavor_hint>\nTone: <flavor_hint>${toneHint}</flavor_hint>\nSetting: <flavor_hint>${setting}</flavor_hint>`,
    },
  ];
}

export function offlineCharacterFlavor(req: CharacterFlavorRequest): CharacterFlavorSuggestion {
  const cls = getClassInfo(req.class);
  const sp = getSpeciesInfo(req.species);
  const pools: Record<string, string[]> = {
    human: ['Alden Voss', 'Maren Hale', 'Garrick Thorne', 'Tamsin Ward'],
    elf: ['Lyraeth Sylvar', 'Caelen Oakhaven', 'Vaelis Starbough', 'Seraia Windmere'],
    dwarf: ['Bram Ironfoot', 'Helga Deepdelver', 'Torin Stonehelm', 'Nora Emberforge'],
    halfling: ['Pip Bramblefoot', 'Rosie Tealeaf', 'Milo Brushgather', 'Lavinia Underhill'],
    dragonborn: ['Rhogar Flamecrest', 'Akra Stormscale', 'Bharash Ashenmaw', 'Sora Goldwing'],
    gnome: ['Boddynock Sparkgear', 'Nissa Cobblewhistle', 'Orryn Glimmergem', 'Tana Copperkettle'],
    half_elf: ['Kaelen Vale', 'Elara Mistbrook', 'Dorian Silverleaf', 'Lirael Fenwick'],
    half_orc: ['Grommash Stonejaw', 'Shautha Redtusk', 'Dench Ironfist', 'Baggi Ashblade'],
    tiefling: ['Mordai Cinder', 'Kallista Vex', 'Damakos Ashveil', 'Orianna Reverie'],
  };
  const names = pools[req.species] ?? pools.human;
  const shift = Math.abs(Math.floor(req.seed)) % names.length;
  const rotated = names.map((_, i) => names[(i + shift) % names.length]);
  return {
    names: req.name_hint?.trim() ? [req.name_hint.trim(), ...rotated.slice(0, 3)] : rotated,
    backstory: `Raised as a ${req.background || 'wanderer'} among the ${sp.label} folk, this ${cls.label} set out along the frontier with steel, wits, and an unpaid debt to settle.`,
    personality_traits: [
      'Scans doorways, sightlines, and quiet corners out of reflex.',
      'Measures strangers by deeds rather than gilded promises.',
    ],
    ideal: 'Stewardship: Strength exists to shield those who cannot shield themselves.',
    bond: 'A missing mentor left behind a sealed charter pointing toward a ruined keep.',
    flaw: 'Struggles to ask for aid even when vitality runs dangerously low.',
    appearance_hook: 'Carries a weathered cloak, neat field repairs on every strap, and watchful eyes.',
  };
}

export function buildEntityGenerationMessages(req: GenerateEntityIpcRequest): ChatMessage[] {
  const concept = sanitizeTaggedBlock(req.concept, 'entity_concept');
  const biomesHint = req.preferred_biomes.length > 0 ? req.preferred_biomes.join(', ') : 'dungeon';
  return [
    {
      role: 'system',
      content: `You forge balanced D&D 5e SRD monsters, NPCs, bosses, and companions. Return ONLY valid JSON matching:
{"name":"string","ac":14,"max_hp":32,"attack_bonus":4,"dpr":10,"save_dc":12,"traits":["string"],"lore":"2-3 evocative sentences","biomes":["${biomesHint}"],"tags":["string"],"visual_hint":"string or null"}
Allowed biomes: ${BIOMES.join(', ')}`,
    },
    {
      role: 'user',
      content: `Kind: ${req.kind}\nTarget CR: ${req.target_cr}\nPreferred biomes: ${biomesHint}\nConcept: <entity_concept>${concept}</entity_concept>`,
    },
  ];
}

export function buildChronicleMapMessages(
  campaignTitle: string,
  chunkText: string,
  fromTurn: number,
  toTurn: number,
): ChatMessage[] {
  return [
    {
      role: 'system',
      content:
        'You extract concise story beats from a D&D 5e campaign log chunk. Return ONLY valid JSON matching: {"key_events":["string"],"npc_fates":["string"],"world_changes":["string"],"unresolved_hooks":["string"],"notable_hero_fates":["string"]}',
    },
    {
      role: 'user',
      content: `Campaign: ${campaignTitle} (Turns ${fromTurn}-${toTurn})\n\n${chunkText}`,
    },
  ];
}

export function buildChronicleReduceMessages(
  campaign: CampaignState,
  beats: ChronicleChunkBeats[],
): ChatMessage[] {
  const partyDesc = campaign.party
    .map((p) => `${p.name} (L${p.level} ${p.species} ${p.class})`)
    .join(', ');
  return [
    {
      role: 'system',
      content:
        'You synthesize a dark-fantasy World Chronicle epilogue in Markdown and a compact Continuity Seed JSON (under ~300 tokens). Return ONLY valid JSON matching:\n{"epilogue_markdown":"# Title\\n...","continuity_seed":{"era_summary":"1-2 sentences","major_factions":["string"],"world_changes":["string"],"notable_npcs":["string"],"unresolved_hooks":["string"],"fallen_or_retired_heroes":["string"]}}',
    },
    {
      role: 'user',
      content: `Campaign: ${campaign.title} (${campaign.difficulty}, ${campaign.turn_index} turns)\nParty: ${partyDesc}\nExtracted Beats:\n${JSON.stringify(beats)}`,
    },
  ];
}

export function resolveValidBiomes(rawBiomes: unknown, preferred: Biome[]): Biome[] {
  const set = new Set<Biome>(BIOMES);
  const out: Biome[] = [];
  if (Array.isArray(rawBiomes)) {
    for (const b of rawBiomes) {
      if (typeof b === 'string') {
        const norm = b.trim().toLowerCase() as Biome;
        if (set.has(norm) && !out.includes(norm)) out.push(norm);
      }
    }
  }
  if (out.length === 0) {
    return preferred.length > 0 ? [...preferred] : ['dungeon'];
  }
  return out;
}

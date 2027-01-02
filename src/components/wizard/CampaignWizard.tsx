import { useEffect, useMemo, useState } from 'react';
import {
  Check,
  ChevronLeft,
  ChevronRight,
  Dices,
  Lock,
  Plus,
  RefreshCw,
  Shield,
  Sparkles,
  Swords,
  Trash2,
  UserPlus,
} from 'lucide-react';
import type {
  Ability,
  AbilityMethod,
  AbilityScores,
  Biome,
  CampaignState,
  CharacterFlavorResult,
  Class,
  CreateCampaignRequest,
  CreateCharacterInput,
  Difficulty,
  DmPersona,
  Lethality,
  Lighting,
  Mood,
  Pacing,
  RolledAbilitySet,
  Skill,
  Species,
  TimeOfDay,
  Verbosity,
  Weather,
} from '../../types/ipc';
import {
  ABILITIES,
  ABILITY_LABEL,
  ABILITY_SHORT,
  BACKGROUNDS,
  BIOMES,
  CLASS_LIST,
  DIFFICULTIES,
  LIGHTINGS,
  MOODS,
  POINT_BUY_BUDGET,
  POINT_BUY_COSTS,
  SKILLS,
  SPECIES_LIST,
  STANDARD_ARRAY,
  TIMES_OF_DAY,
  WEATHERS,
  abilityModifier,
  computeArmorClass,
  formatError,
  formatMod,
  formatSnakeLabel,
  getClassInfo,
  getSpeciesInfo,
  pointBuySpent,
  starterPackForClass,
} from '../../lib/srd';
import { api } from '../../lib/tauri';
import { SceneBackdrop } from '../visuals/SceneBackdrop';
import { ItemRenderer } from '../visuals/ItemRenderer';

interface CampaignWizardProps {
  graphicsModular?: boolean;
  onCreated: (campaign: CampaignState) => void;
  onCancel?: () => void;
}

const STEPS = [
  'Campaign & DM',
  'Hero Identity',
  'Ability Scores',
  'Skills & Gear',
  'Review & Embark',
] as const;

function recommendedStandardArray(cls: Class): AbilityScores {
  const order = getClassInfo(cls).recommendedAbilities;
  const scores: AbilityScores = {
    strength: 10,
    dexterity: 10,
    constitution: 10,
    intelligence: 10,
    wisdom: 10,
    charisma: 10,
  };
  order.forEach((ab, i) => {
    scores[ab] = STANDARD_ARRAY[i];
  });
  return scores;
}

export function CampaignWizard({
  graphicsModular = true,
  onCreated,
  onCancel,
}: CampaignWizardProps) {
  const [step, setStep] = useState(0);
  const [personas, setPersonas] = useState<DmPersona[]>([]);

  // Step 1: Campaign & DM
  const [title, setTitle] = useState('The Lanterns of Emberfall');
  const [difficulty, setDifficulty] = useState<Difficulty>('adventurer');
  const [personaId, setPersonaId] = useState('classic_chronicler');
  const [verbosity, setVerbosity] = useState<Verbosity>('balanced');
  const [lethality, setLethality] = useState<Lethality>('balanced');
  const [humor, setHumor] = useState<number>(3);
  const [pacing, setPacing] = useState<Pacing>('plot_driven');
  const [biome, setBiome] = useState<Biome>('tavern');
  const [timeOfDay, setTimeOfDay] = useState<TimeOfDay>('night');
  const [weather, setWeather] = useState<Weather>('embers');
  const [lighting, setLighting] = useState<Lighting>('torchlight_flicker');
  const [mood, setMood] = useState<Mood>('mysterious');

  // Step 2: Hero Identity
  const [heroName, setHeroName] = useState('Alden Voss');
  const [species, setSpecies] = useState<Species>('human');
  const [heroClass, setHeroClass] = useState<Class>('fighter');
  const [background, setBackground] = useState('Soldier');
  const [flavorSeed, setFlavorSeed] = useState(1);
  const [flavorResult, setFlavorResult] = useState<CharacterFlavorResult | null>(null);
  const [flavorLoading, setFlavorLoading] = useState(false);

  // Step 3: Ability Scores
  const [abilityMethod, setAbilityMethod] = useState<AbilityMethod>('standard_array');
  const [abilities, setAbilities] = useState<AbilityScores>(() =>
    recommendedStandardArray('fighter'),
  );
  const [rolledSet, setRolledSet] = useState<RolledAbilitySet | null>(null);
  const [rollingScores, setRollingScores] = useState(false);

  // Step 4: Skills & Gear
  const [selectedSkills, setSelectedSkills] = useState<Skill[]>(() =>
    getClassInfo('fighter').recommendedSkills,
  );
  const [useStarterPack, setUseStarterPack] = useState(true);

  // Step 5: Party Roster & Submit
  const [partyDraft, setPartyDraft] = useState<CreateCharacterInput[]>([]);
  const [submitting, setSubmitting] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => {
    api.listDmPersonas().then((list) => {
      setPersonas(list);
      const first = list.find((p) => p.id === 'classic_chronicler') ?? list[0];
      if (first) {
        setPersonaId(first.id);
        setVerbosity(first.verbosity);
        setLethality(first.lethality);
        setHumor(first.humor);
        setPacing(first.pacing);
      }
    });
  }, []);

  const classInfo = useMemo(() => getClassInfo(heroClass), [heroClass]);
  const speciesInfo = useMemo(() => getSpeciesInfo(species), [species]);
  const starterPack = useMemo(() => starterPackForClass(heroClass), [heroClass]);

  const previewHp = Math.max(
    1,
    classInfo.hitDie + abilityModifier(abilities.constitution),
  );
  const previewAc = useMemo(
    () =>
      computeArmorClass({
        abilities,
        class: heroClass,
        inventory: useStarterPack ? starterPack.items : [],
        equipped_armor_id: useStarterPack ? starterPack.equippedArmorId : null,
        equipped_shield_id: useStarterPack ? starterPack.equippedShieldId : null,
      }),
    [abilities, heroClass, starterPack, useStarterPack],
  );

  function selectPersona(p: DmPersona) {
    setPersonaId(p.id);
    setVerbosity(p.verbosity);
    setLethality(p.lethality);
    setHumor(p.humor);
    setPacing(p.pacing);
  }

  function handleClassChange(nextClass: Class) {
    setHeroClass(nextClass);
    setSelectedSkills(getClassInfo(nextClass).recommendedSkills);
    if (abilityMethod === 'standard_array') {
      setAbilities(recommendedStandardArray(nextClass));
    }
  }

  function handleMethodChange(next: AbilityMethod) {
    setAbilityMethod(next);
    if (next === 'standard_array') {
      setAbilities(recommendedStandardArray(heroClass));
    } else if (next === 'point_buy') {
      setAbilities({
        strength: 10,
        dexterity: 10,
        constitution: 10,
        intelligence: 10,
        wisdom: 10,
        charisma: 10,
      });
    } else if (next === 'roll4d6_drop_lowest') {
      void handleRollAbilities();
    }
  }

  async function handleRollAbilities() {
    setRollingScores(true);
    setError(null);
    try {
      const res = await api.rollAbilityScores();
      setRolledSet(res);
      const sortedDesc = [...res.scores].sort((a, b) => b - a);
      const order = classInfo.recommendedAbilities;
      const mapped: AbilityScores = {
        strength: 10,
        dexterity: 10,
        constitution: 10,
        intelligence: 10,
        wisdom: 10,
        charisma: 10,
      };
      order.forEach((ab, idx) => {
        mapped[ab] = sortedDesc[idx];
      });
      setAbilities(mapped);
    } catch (err) {
      setError(formatError(err));
    } finally {
      setRollingScores(false);
    }
  }

  async function handleFlavorSpark() {
    setFlavorLoading(true);
    setError(null);
    try {
      const nextSeed = flavorSeed + 1;
      setFlavorSeed(nextSeed);
      const res = await api.suggestCharacterFlavor({
        species,
        class: heroClass,
        background,
        name_hint: heroName.trim() || null,
        tone_hint: formatSnakeLabel(mood),
        campaign_setting: title.trim() || null,
        seed: nextSeed,
      });
      setFlavorResult(res);
    } catch (err) {
      setError(formatError(err));
    } finally {
      setFlavorLoading(false);
    }
  }

  function swapStandardArray(ability: Ability, nextVal: number) {
    const prevVal = abilities[ability];
    const otherAbility = ABILITIES.find((a) => a !== ability && abilities[a] === nextVal);
    const updated = { ...abilities, [ability]: nextVal };
    if (otherAbility) {
      updated[otherAbility] = prevVal;
    }
    setAbilities(updated);
  }

  function adjustPointBuy(ability: Ability, delta: number) {
    const next = abilities[ability] + delta;
    if (next < 8 || next > 15) return;
    const candidate = { ...abilities, [ability]: next };
    if (pointBuySpent(candidate) <= POINT_BUY_BUDGET) {
      setAbilities(candidate);
    }
  }

  function toggleSkill(sk: Skill) {
    setSelectedSkills((prev) =>
      prev.includes(sk) ? prev.filter((s) => s !== sk) : [...prev, sk],
    );
  }

  function buildCurrentHeroInput(): CreateCharacterInput {
    return {
      name: heroName.trim() || 'Unnamed Hero',
      species,
      class: heroClass,
      background: background.trim() || 'Wanderer',
      ability_method: abilityMethod,
      abilities: { ...abilities },
      skill_proficiencies: [...selectedSkills],
      starting_items: useStarterPack ? starterPack.items : [],
      equipped_weapon_id: useStarterPack ? starterPack.equippedWeaponId : null,
      equipped_armor_id: useStarterPack ? starterPack.equippedArmorId : null,
      equipped_shield_id: useStarterPack ? starterPack.equippedShieldId : null,
    };
  }

  function handleAddHeroToPartyAndCreateAnother() {
    const hero = buildCurrentHeroInput();
    setPartyDraft((prev) => [...prev, hero]);
    setHeroName(`Companion ${partyDraft.length + 2}`);
    setHeroClass('cleric');
    setSpecies('elf');
    setSelectedSkills(getClassInfo('cleric').recommendedSkills);
    setAbilities(recommendedStandardArray('cleric'));
    setAbilityMethod('standard_array');
    setFlavorResult(null);
    setStep(1);
  }

  async function handleEmbark() {
    setError(null);
    if (!title.trim()) {
      setError('Campaign title cannot be empty.');
      return;
    }
    const finalParty =
      partyDraft.length > 0 ? partyDraft : [buildCurrentHeroInput()];

    const req: CreateCampaignRequest = {
      title: title.trim(),
      difficulty,
      persona_id: personaId,
      persona_sliders: {
        verbosity,
        lethality,
        humor,
        pacing,
      },
      initial_scene: {
        biome,
        time_of_day: timeOfDay,
        weather,
        lighting,
        mood,
      },
      party: finalParty,
    };

    setSubmitting(true);
    try {
      const created = await api.createCampaign(req);
      onCreated(created);
    } catch (err) {
      setError(formatError(err));
    } finally {
      setSubmitting(false);
    }
  }

  const spentPoints = pointBuySpent(abilities);
  const canProceed =
    step === 0
      ? title.trim().length > 0
      : step === 1
        ? heroName.trim().length > 0
        : step === 2
          ? abilityMethod !== 'point_buy' || spentPoints <= POINT_BUY_BUDGET
          : true;

  return (
    <div className="safe-bottom-lg md-safe-bottom-xl mx-auto flex h-full w-full max-w-4xl flex-col overflow-hidden p-4 md:p-6">
      {/* Header + Step Indicator */}
      <div className="mb-4 flex flex-wrap items-center justify-between gap-2">
        <div>
          <h1 className="font-serif text-2xl font-bold text-parchment-50">
            5-Step Guided Campaign &amp; Hero Forge
          </h1>
          <p className="text-xs text-parchment-400">
            5e SRD 5.1/5.2 rules enforced deterministically by Rust · Levels 1–5
          </p>
        </div>
        {onCancel && (
          <button
            type="button"
            onClick={onCancel}
            className="rounded-lg border border-obsidian-700 px-3 py-1.5 text-xs text-parchment-300 hover:bg-obsidian-800"
          >
            Back to Campaigns
          </button>
        )}
      </div>

      {/* Stepper Bar */}
      <ol className="mb-5 grid grid-cols-5 gap-2">
        {STEPS.map((label, idx) => {
          const active = idx === step;
          const done = idx < step;
          return (
            <button
              key={label}
              type="button"
              onClick={() => idx <= step && setStep(idx)}
              className={`flex items-center gap-2 rounded-xl border px-3 py-2 text-left text-xs transition ${
                active
                  ? 'border-amber-400 bg-amber-500/15 text-amber-200'
                  : done
                    ? 'border-emerald-500/35 bg-emerald-500/10 text-emerald-200'
                    : 'border-obsidian-800 bg-obsidian-900/60 text-parchment-400'
              }`}
            >
              <span
                className={`flex h-5 w-5 shrink-0 items-center justify-center rounded-full font-mono text-[11px] font-bold ${
                  active
                    ? 'bg-amber-400 text-obsidian-950'
                    : done
                      ? 'bg-emerald-500 text-obsidian-950'
                      : 'bg-obsidian-800 text-parchment-400'
                }`}
              >
                {done ? <Check className="h-3 w-3" /> : idx + 1}
              </span>
              <span className="hidden truncate font-medium sm:inline">{label}</span>
            </button>
          );
        })}
      </ol>

      {/* Main Step Card */}
      <div className="flex-1 overflow-y-auto rounded-2xl border border-obsidian-700/80 bg-obsidian-900/90 p-5 space-y-5">
        {/* STEP 1: Campaign & DM */}
        {step === 0 && (
          <>
            <div className="space-y-1.5">
              <label className="text-xs font-semibold uppercase tracking-wider text-parchment-400">
                Campaign Title
              </label>
              <input
                type="text"
                value={title}
                onChange={(e) => setTitle(e.target.value)}
                placeholder="Enter your campaign title..."
                className="w-full rounded-xl border border-obsidian-700 bg-obsidian-950 px-3.5 py-2.5 text-sm text-parchment-50 focus:border-amber-500 focus:outline-none"
              />
            </div>

            <div className="space-y-2">
              <label className="text-xs font-semibold uppercase tracking-wider text-parchment-400">
                Difficulty Profile
              </label>
              <div className="grid grid-cols-1 gap-2 sm:grid-cols-2">
                {DIFFICULTIES.map((d) => (
                  <button
                    key={d.id}
                    type="button"
                    onClick={() => setDifficulty(d.id)}
                    className={`rounded-xl border p-3 text-left transition ${
                      difficulty === d.id
                        ? d.ironmanLocked
                          ? 'border-red-500 bg-red-500/15'
                          : 'border-amber-400 bg-amber-500/15'
                        : 'border-obsidian-700 bg-obsidian-950/70 hover:border-obsidian-500'
                    }`}
                  >
                    <div className="flex items-center justify-between">
                      <span className="flex items-center gap-1.5 text-sm font-semibold text-parchment-50">
                        {d.ironmanLocked && <Lock className="h-3.5 w-3.5 text-red-400" />}
                        {d.label}
                      </span>
                      <span className="font-mono text-[11px] text-parchment-300">
                        HP {d.enemyHpMult} · Dmg {d.enemyDmgMult} · {d.dcOffset}
                      </span>
                    </div>
                    <p className="mt-1 text-xs text-parchment-300">{d.tagline}</p>
                  </button>
                ))}
              </div>
            </div>

            <div className="space-y-2">
              <label className="text-xs font-semibold uppercase tracking-wider text-parchment-400">
                DM Persona &amp; Style Sliders
              </label>
              <div className="grid grid-cols-1 gap-2 sm:grid-cols-2 lg:grid-cols-3">
                {personas.map((p) => (
                  <button
                    key={p.id}
                    type="button"
                    onClick={() => selectPersona(p)}
                    className={`rounded-xl border p-2.5 text-left transition ${
                      personaId === p.id
                        ? 'border-amber-400 bg-amber-500/15'
                        : 'border-obsidian-700 bg-obsidian-950/70 hover:border-obsidian-500'
                    }`}
                  >
                    <div className="text-xs font-semibold text-parchment-50">{p.name}</div>
                    <p className="mt-1 line-clamp-2 text-[11px] text-parchment-400">
                      {p.style_prompt}
                    </p>
                  </button>
                ))}
              </div>

              <div className="grid grid-cols-2 gap-3 rounded-xl border border-obsidian-700 bg-obsidian-950/60 p-3 sm:grid-cols-4 text-xs">
                <div>
                  <label className="text-[11px] text-parchment-400">Verbosity</label>
                  <select
                    value={verbosity}
                    onChange={(e) => setVerbosity(e.target.value as Verbosity)}
                    className="mt-1 w-full rounded border border-obsidian-700 bg-obsidian-900 px-2 py-1 text-xs text-parchment-100"
                  >
                    <option value="concise">Concise</option>
                    <option value="balanced">Balanced</option>
                    <option value="detailed">Detailed</option>
                  </select>
                </div>
                <div>
                  <label className="text-[11px] text-parchment-400">Lethality</label>
                  <select
                    value={lethality}
                    onChange={(e) => setLethality(e.target.value as Lethality)}
                    className="mt-1 w-full rounded border border-obsidian-700 bg-obsidian-900 px-2 py-1 text-xs text-parchment-100"
                  >
                    <option value="forgiving">Forgiving</option>
                    <option value="balanced">Balanced</option>
                    <option value="brutal">Brutal</option>
                  </select>
                </div>
                <div>
                  <label className="text-[11px] text-parchment-400">Pacing</label>
                  <select
                    value={pacing}
                    onChange={(e) => setPacing(e.target.value as Pacing)}
                    className="mt-1 w-full rounded border border-obsidian-700 bg-obsidian-900 px-2 py-1 text-xs text-parchment-100"
                  >
                    <option value="plot_driven">Plot Driven</option>
                    <option value="reactive">Reactive</option>
                    <option value="sandbox">Sandbox</option>
                  </select>
                </div>
                <div>
                  <label className="flex justify-between text-[11px] text-parchment-400">
                    <span>Humor</span>
                    <span className="font-mono text-amber-300">{humor}/10</span>
                  </label>
                  <input
                    type="range"
                    min={0}
                    max={10}
                    value={humor}
                    onChange={(e) => setHumor(Number(e.target.value))}
                    className="mt-2 w-full accent-amber-500"
                  />
                </div>
              </div>
            </div>

            {/* Opening Scene + Live 3-Layer Modular Preview */}
            <div className="space-y-3">
              <label className="text-xs font-semibold uppercase tracking-wider text-parchment-400">
                Opening Scene Atmosphere (Live 3-Layer Modular Preview)
              </label>

              <SceneBackdrop
                scene={{
                  biome,
                  time_of_day: timeOfDay,
                  weather,
                  lighting,
                  mood,
                }}
                graphicsModular={graphicsModular}
                previewMode
              />

              <div className="grid grid-cols-2 gap-3 sm:grid-cols-5 text-xs">
                <div>
                  <label className="text-[11px] text-parchment-400">Starting Biome</label>
                  <select
                    value={biome}
                    onChange={(e) => setBiome(e.target.value as Biome)}
                    className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-100"
                  >
                    {BIOMES.map((b) => (
                      <option key={b} value={b}>
                        {formatSnakeLabel(b)}
                      </option>
                    ))}
                  </select>
                </div>
                <div>
                  <label className="text-[11px] text-parchment-400">Time</label>
                  <select
                    value={timeOfDay}
                    onChange={(e) => setTimeOfDay(e.target.value as TimeOfDay)}
                    className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-100"
                  >
                    {TIMES_OF_DAY.map((t) => (
                      <option key={t} value={t}>
                        {formatSnakeLabel(t)}
                      </option>
                    ))}
                  </select>
                </div>
                <div>
                  <label className="text-[11px] text-parchment-400">Weather</label>
                  <select
                    value={weather}
                    onChange={(e) => setWeather(e.target.value as Weather)}
                    className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-100"
                  >
                    {WEATHERS.map((w) => (
                      <option key={w} value={w}>
                        {formatSnakeLabel(w)}
                      </option>
                    ))}
                  </select>
                </div>
                <div>
                  <label className="text-[11px] text-parchment-400">Lighting</label>
                  <select
                    value={lighting}
                    onChange={(e) => setLighting(e.target.value as Lighting)}
                    className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-100"
                  >
                    {LIGHTINGS.map((l) => (
                      <option key={l} value={l}>
                        {formatSnakeLabel(l)}
                      </option>
                    ))}
                  </select>
                </div>
                <div>
                  <label className="text-[11px] text-parchment-400">Mood</label>
                  <select
                    value={mood}
                    onChange={(e) => setMood(e.target.value as Mood)}
                    className="mt-1 w-full rounded-lg border border-obsidian-700 bg-obsidian-950 px-2.5 py-1.5 text-parchment-100"
                  >
                    {MOODS.map((m) => (
                      <option key={m} value={m}>
                        {formatSnakeLabel(m)}
                      </option>
                    ))}
                  </select>
                </div>
              </div>
            </div>
          </>
        )}

        {/* STEP 2: Hero Identity + Flavor Spark */}
        {step === 1 && (
          <>
            <div className="grid grid-cols-1 gap-4 sm:grid-cols-2">
              <div className="space-y-1.5">
                <label className="text-xs font-semibold uppercase tracking-wider text-parchment-400">
                  Hero Name
                </label>
                <input
                  type="text"
                  value={heroName}
                  onChange={(e) => setHeroName(e.target.value)}
                  className="w-full rounded-xl border border-obsidian-700 bg-obsidian-950 px-3.5 py-2 text-sm text-parchment-50 focus:border-amber-500 focus:outline-none"
                />
              </div>

              <div className="space-y-1.5">
                <label className="text-xs font-semibold uppercase tracking-wider text-parchment-400">
                  Background
                </label>
                <select
                  value={background}
                  onChange={(e) => setBackground(e.target.value)}
                  className="w-full rounded-xl border border-obsidian-700 bg-obsidian-950 px-3 py-2 text-sm text-parchment-100"
                >
                  {BACKGROUNDS.map((bg) => (
                    <option key={bg} value={bg}>
                      {bg}
                    </option>
                  ))}
                </select>
              </div>
            </div>

            <div className="space-y-2">
              <label className="text-xs font-semibold uppercase tracking-wider text-parchment-400">
                Species ({speciesInfo.speedFt} ft speed)
              </label>
              <div className="grid grid-cols-3 gap-2">
                {SPECIES_LIST.map((sp) => (
                  <button
                    key={sp.id}
                    type="button"
                    onClick={() => setSpecies(sp.id)}
                    className={`rounded-xl border p-2.5 text-left transition ${
                      species === sp.id
                        ? 'border-amber-400 bg-amber-500/15'
                        : 'border-obsidian-700 bg-obsidian-950/70 hover:border-obsidian-500'
                    }`}
                  >
                    <div className="text-xs font-semibold text-parchment-100">{sp.label}</div>
                    <div className="mt-0.5 text-[11px] text-parchment-400">{sp.summary}</div>
                  </button>
                ))}
              </div>
            </div>

            <div className="space-y-2">
              <label className="text-xs font-semibold uppercase tracking-wider text-parchment-400">
                Class (SRD 5.1/5.2)
              </label>
              <div className="grid grid-cols-2 gap-2 sm:grid-cols-3">
                {CLASS_LIST.map((c) => (
                  <button
                    key={c.id}
                    type="button"
                    onClick={() => handleClassChange(c.id)}
                    className={`rounded-xl border p-2.5 text-left transition ${
                      heroClass === c.id
                        ? 'border-amber-400 bg-amber-500/15'
                        : 'border-obsidian-700 bg-obsidian-950/70 hover:border-obsidian-500'
                    }`}
                  >
                    <div className="flex items-center justify-between">
                      <span className="text-xs font-semibold text-parchment-100">{c.label}</span>
                      <span className="font-mono text-[10px] text-amber-300">d{c.hitDie}</span>
                    </div>
                    <p className="mt-0.5 text-[11px] text-parchment-400">{c.summary}</p>
                  </button>
                ))}
              </div>
            </div>

            {/* AI / Offline Flavor Spark */}
            <div className="rounded-xl border border-amber-500/30 bg-amber-500/5 p-3.5 space-y-3">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div>
                  <div className="flex items-center gap-1.5 text-xs font-semibold text-amber-200">
                    <Sparkles className="h-4 w-4 text-amber-400" />
                    Character Flavor Spark (AI + Offline Fallback)
                  </div>
                  <p className="text-[11px] text-parchment-400">
                    Generate fitting names, backstory, traits, ideal, bond, and flaw.
                  </p>
                </div>
                <button
                  type="button"
                  disabled={flavorLoading}
                  onClick={handleFlavorSpark}
                  className="inline-flex items-center gap-1.5 rounded-lg bg-amber-500 px-3 py-1.5 text-xs font-semibold text-obsidian-950 hover:bg-amber-400 disabled:opacity-50"
                >
                  <RefreshCw className={`h-3.5 w-3.5 ${flavorLoading ? 'animate-spin' : ''}`} />
                  {flavorLoading ? 'Generating...' : 'Spark Flavor'}
                </button>
              </div>

              {flavorResult && (
                <div className="space-y-2 rounded-lg border border-obsidian-700 bg-obsidian-950/80 p-3 text-xs">
                  <div className="flex flex-wrap items-center gap-1.5">
                    <span className="text-parchment-400">Pick Name:</span>
                    {flavorResult.suggestion.names.map((n) => (
                      <button
                        key={n}
                        type="button"
                        onClick={() => setHeroName(n)}
                        className="rounded-full border border-amber-500/40 bg-amber-500/10 px-2.5 py-0.5 text-amber-200 hover:bg-amber-500/25"
                      >
                        {n}
                      </button>
                    ))}
                    <span className="ml-auto text-[10px] text-parchment-400">
                      {flavorResult.used_offline_fallback ? 'Offline Table' : 'LLM Generated'}
                    </span>
                  </div>
                  <p className="narrative-prose text-parchment-200">
                    {flavorResult.suggestion.backstory}
                  </p>
                  <div className="grid grid-cols-1 gap-1.5 text-[11px] text-parchment-300 sm:grid-cols-2">
                    <div>
                      <strong className="text-parchment-100">Ideal:</strong>{' '}
                      {flavorResult.suggestion.ideal}
                    </div>
                    <div>
                      <strong className="text-parchment-100">Bond:</strong>{' '}
                      {flavorResult.suggestion.bond}
                    </div>
                    <div>
                      <strong className="text-parchment-100">Flaw:</strong>{' '}
                      {flavorResult.suggestion.flaw}
                    </div>
                    <div>
                      <strong className="text-parchment-100">Look:</strong>{' '}
                      {flavorResult.suggestion.appearance_hook}
                    </div>
                  </div>
                </div>
              )}
            </div>
          </>
        )}

        {/* STEP 3: Ability Scores */}
        {step === 2 && (
          <>
            <div className="flex flex-wrap items-center justify-between gap-2">
              <div className="flex gap-2">
                {(
                  [
                    { id: 'standard_array', label: 'Standard Array' },
                    { id: 'point_buy', label: 'Point Buy (27)' },
                    { id: 'roll4d6_drop_lowest', label: 'Roll 4d6 Drop Lowest' },
                  ] as const
                ).map((m) => (
                  <button
                    key={m.id}
                    type="button"
                    onClick={() => handleMethodChange(m.id)}
                    className={`rounded-xl border px-3 py-1.5 text-xs font-medium transition ${
                      abilityMethod === m.id
                        ? 'border-amber-400 bg-amber-500/15 text-amber-200'
                        : 'border-obsidian-700 bg-obsidian-950 text-parchment-300 hover:border-obsidian-500'
                    }`}
                  >
                    {m.label}
                  </button>
                ))}
              </div>

              {abilityMethod === 'standard_array' && (
                <button
                  type="button"
                  onClick={() => setAbilities(recommendedStandardArray(heroClass))}
                  className="rounded-lg border border-obsidian-600 bg-obsidian-800 px-3 py-1.5 text-xs text-parchment-200 hover:border-amber-500/50"
                >
                  Auto-Assign for {classInfo.label}
                </button>
              )}

              {abilityMethod === 'point_buy' && (
                <div className="rounded-lg border border-amber-500/35 bg-amber-500/10 px-3 py-1 font-mono text-xs text-amber-200">
                  Budget: {POINT_BUY_BUDGET - spentPoints} / {POINT_BUY_BUDGET} pts left
                </div>
              )}

              {abilityMethod === 'roll4d6_drop_lowest' && (
                <button
                  type="button"
                  disabled={rollingScores}
                  onClick={handleRollAbilities}
                  className="inline-flex items-center gap-1.5 rounded-lg bg-amber-500 px-3 py-1.5 text-xs font-semibold text-obsidian-950 hover:bg-amber-400 disabled:opacity-50"
                >
                  <Dices className="h-3.5 w-3.5" />
                  {rollingScores ? 'Rolling...' : 'Roll New Set (Rust RNG)'}
                </button>
              )}
            </div>

            {/* Rolled Breakdown Chips */}
            {abilityMethod === 'roll4d6_drop_lowest' && rolledSet && (
              <div className="flex flex-wrap gap-2 rounded-xl border border-obsidian-700 bg-obsidian-950/70 p-3 text-xs">
                <span className="text-parchment-400 self-center">Rolled Dice:</span>
                {rolledSet.breakdowns.map((dice, idx) => (
                  <div
                    key={idx}
                    className="rounded-lg border border-obsidian-700 bg-obsidian-900 px-2.5 py-1 font-mono"
                  >
                    <strong className="text-amber-300">{rolledSet.scores[idx]}</strong>{' '}
                    <span className="text-[11px] text-parchment-400">
                      (<span className="line-through text-red-400/70">{dice[0]}</span>,{' '}
                      {dice[1]}, {dice[2]}, {dice[3]})
                    </span>
                  </div>
                ))}
              </div>
            )}

            <div className="grid grid-cols-2 gap-3 sm:grid-cols-3">
              {ABILITIES.map((ab) => {
                const score = abilities[ab];
                const mod = abilityModifier(score);
                return (
                  <div
                    key={ab}
                    className="rounded-xl border border-obsidian-700 bg-obsidian-950/80 p-3.5 text-center space-y-2"
                  >
                    <div className="text-xs font-semibold uppercase tracking-wider text-parchment-400">
                      {ABILITY_LABEL[ab]}
                    </div>
                    <div className="font-mono text-2xl font-bold text-amber-300">
                      {formatMod(mod)}
                    </div>

                    {abilityMethod === 'standard_array' && (
                      <select
                        value={score}
                        onChange={(e) => swapStandardArray(ab, Number(e.target.value))}
                        className="w-full rounded-lg border border-obsidian-600 bg-obsidian-900 px-2 py-1 text-center font-mono text-sm text-parchment-100"
                      >
                        {STANDARD_ARRAY.map((v) => (
                          <option key={v} value={v}>
                            {v}
                          </option>
                        ))}
                      </select>
                    )}

                    {abilityMethod === 'point_buy' && (
                      <div className="flex items-center justify-center gap-2">
                        <button
                          type="button"
                          onClick={() => adjustPointBuy(ab, -1)}
                          disabled={score <= 8}
                          className="h-7 w-7 rounded-md border border-obsidian-600 bg-obsidian-800 font-bold text-parchment-100 hover:bg-obsidian-700 disabled:opacity-35"
                        >
                          -
                        </button>
                        <span className="w-10 font-mono text-base font-bold text-parchment-50">
                          {score}
                        </span>
                        <button
                          type="button"
                          onClick={() => adjustPointBuy(ab, 1)}
                          disabled={
                            score >= 15 ||
                            spentPoints + ((POINT_BUY_COSTS[score + 1] ?? 99) - (POINT_BUY_COSTS[score] ?? 0)) >
                              POINT_BUY_BUDGET
                          }
                          className="h-7 w-7 rounded-md border border-obsidian-600 bg-obsidian-800 font-bold text-parchment-100 hover:bg-obsidian-700 disabled:opacity-35"
                        >
                          +
                        </button>
                      </div>
                    )}

                    {abilityMethod === 'roll4d6_drop_lowest' && (
                      <input
                        type="number"
                        min={3}
                        max={18}
                        value={score}
                        onChange={(e) =>
                          setAbilities((prev) => ({
                            ...prev,
                            [ab]: Math.max(3, Math.min(18, Number(e.target.value) || 3)),
                          }))
                        }
                        className="w-20 rounded-lg border border-obsidian-600 bg-obsidian-900 px-2 py-1 text-center font-mono text-sm text-parchment-100"
                      />
                    )}
                  </div>
                );
              })}
            </div>
          </>
        )}

        {/* STEP 4: Skills & Starting Loadout */}
        {step === 3 && (
          <>
            {/* Live L1 Stats Strip */}
            <div className="grid grid-cols-4 gap-2 rounded-xl border border-amber-500/30 bg-amber-500/5 p-3 text-center text-xs">
              <div>
                <div className="text-parchment-400">Level 1 HP</div>
                <div className="font-mono text-lg font-bold text-rose-300">{previewHp}</div>
              </div>
              <div>
                <div className="text-parchment-400">Armor Class</div>
                <div className="font-mono text-lg font-bold text-sky-300">{previewAc}</div>
              </div>
              <div>
                <div className="text-parchment-400">Initiative</div>
                <div className="font-mono text-lg font-bold text-parchment-100">
                  {formatMod(abilityModifier(abilities.dexterity))}
                </div>
              </div>
              <div>
                <div className="text-parchment-400">Speed</div>
                <div className="font-mono text-lg font-bold text-parchment-100">
                  {speciesInfo.speedFt} ft
                </div>
              </div>
            </div>

            <div className="space-y-2">
              <div className="flex items-center justify-between">
                <label className="text-xs font-semibold uppercase tracking-wider text-parchment-400">
                  Skill Proficiencies ({selectedSkills.length} selected)
                </label>
                <button
                  type="button"
                  onClick={() => setSelectedSkills(classInfo.recommendedSkills)}
                  className="text-xs text-amber-300 hover:underline"
                >
                  Reset to {classInfo.label} Recommended
                </button>
              </div>
              <div className="grid grid-cols-2 gap-1.5 sm:grid-cols-3">
                {SKILLS.map((sk) => {
                  const active = selectedSkills.includes(sk.id);
                  const mod =
                    abilityModifier(abilities[sk.ability]) + (active ? 2 : 0);
                  return (
                    <button
                      key={sk.id}
                      type="button"
                      onClick={() => toggleSkill(sk.id)}
                      className={`flex items-center justify-between rounded-lg border px-2.5 py-1.5 text-xs transition ${
                        active
                          ? 'border-amber-400/70 bg-amber-500/15 text-amber-100'
                          : 'border-obsidian-700 bg-obsidian-950 text-parchment-300 hover:border-obsidian-500'
                      }`}
                    >
                      <span>
                        {sk.label}{' '}
                        <span className="text-[10px] text-parchment-400">
                          ({ABILITY_SHORT[sk.ability]})
                        </span>
                      </span>
                      <span className="font-mono font-semibold">{formatMod(mod)}</span>
                    </button>
                  );
                })}
              </div>
            </div>

            <div className="space-y-2 rounded-xl border border-obsidian-700 bg-obsidian-950/70 p-3.5">
              <label className="flex items-center justify-between text-xs font-semibold text-parchment-100 cursor-pointer">
                <span className="inline-flex items-center gap-1.5">
                  <Shield className="h-4 w-4 text-amber-400" />
                  Equip Curated {classInfo.label} Starting Pack
                </span>
                <input
                  type="checkbox"
                  checked={useStarterPack}
                  onChange={(e) => setUseStarterPack(e.target.checked)}
                  className="accent-amber-500"
                />
              </label>
              {useStarterPack && (
                <div className="grid grid-cols-1 gap-2 pt-1.5 sm:grid-cols-2">
                  {starterPack.items.map((item) => {
                    const isEq =
                      item.id === starterPack.equippedWeaponId ||
                      item.id === starterPack.equippedArmorId ||
                      item.id === starterPack.equippedShieldId;
                    return (
                      <div
                        key={item.id}
                        className="flex items-center gap-2.5 rounded-lg border border-obsidian-700/90 bg-obsidian-900/90 p-2"
                      >
                        <ItemRenderer item={item} size="xs" equipped={isEq} />
                        <div className="min-w-0 flex-1">
                          <div className="truncate text-xs font-medium text-parchment-100">
                            {item.name}
                          </div>
                          <div className="truncate text-[10px] text-parchment-400">
                            {formatSnakeLabel(item.visual.material)}
                            {item.visual.elemental !== 'none'
                              ? ` · ${formatSnakeLabel(item.visual.elemental)}`
                              : ''}
                            {isEq ? ' · Equipped' : ''}
                          </div>
                        </div>
                      </div>
                    );
                  })}
                </div>
              )}
            </div>
          </>
        )}

        {/* STEP 5: Review & Embark */}
        {step === 4 && (
          <>
            <div className="rounded-xl border border-amber-500/35 bg-amber-500/5 p-4 space-y-2">
              <div className="flex flex-wrap items-center justify-between gap-2">
                <h3 className="font-serif text-lg font-bold text-parchment-50">{title}</h3>
                <span
                  className={`rounded-full px-2.5 py-0.5 text-xs font-semibold ${
                    difficulty === 'ironman'
                      ? 'bg-red-500/20 text-red-300'
                      : 'bg-amber-500/20 text-amber-200'
                  }`}
                >
                  {formatSnakeLabel(difficulty)}
                </span>
              </div>
              <p className="text-xs text-parchment-300">
                DM Persona: <strong>{personas.find((p) => p.id === personaId)?.name ?? personaId}</strong> ·
                Scene: {formatSnakeLabel(biome)}, {formatSnakeLabel(timeOfDay)},{' '}
                {formatSnakeLabel(lighting)}, {formatSnakeLabel(mood)}
              </p>
            </div>

            <div className="space-y-2">
              <div className="flex items-center justify-between">
                <h4 className="text-xs font-semibold uppercase tracking-wider text-parchment-400">
                  Adventuring Party ({(partyDraft.length > 0 ? partyDraft : [buildCurrentHeroInput()]).length})
                </h4>
                <button
                  type="button"
                  onClick={handleAddHeroToPartyAndCreateAnother}
                  className="inline-flex items-center gap-1 rounded-lg border border-obsidian-600 bg-obsidian-800 px-2.5 py-1 text-xs text-parchment-200 hover:border-amber-500/50"
                >
                  <UserPlus className="h-3.5 w-3.5" />
                  Add Another Party Member
                </button>
              </div>

              <div className="space-y-2">
                {(partyDraft.length > 0 ? partyDraft : [buildCurrentHeroInput()]).map(
                  (member, idx) => (
                    <div
                      key={idx}
                      className="flex flex-wrap items-center justify-between gap-2 rounded-xl border border-obsidian-700 bg-obsidian-950/70 p-3 text-xs"
                    >
                      <div>
                        <div className="text-sm font-semibold text-parchment-50">
                          {member.name}
                        </div>
                        <div className="text-parchment-400">
                          Level 1 {formatSnakeLabel(member.species)} {formatSnakeLabel(member.class)}{' '}
                          · {member.background} · {member.starting_items.length} starting items
                        </div>
                      </div>
                      <div className="flex items-center gap-3 font-mono text-[11px] text-parchment-300">
                        <span>
                          STR {member.abilities.strength} DEX {member.abilities.dexterity} CON{' '}
                          {member.abilities.constitution}
                        </span>
                        {partyDraft.length > 1 && (
                          <button
                            type="button"
                            onClick={() =>
                              setPartyDraft((prev) => prev.filter((_, i) => i !== idx))
                            }
                            className="text-red-400 hover:text-red-300"
                            title="Remove party member"
                          >
                            <Trash2 className="h-3.5 w-3.5" />
                          </button>
                        )}
                      </div>
                    </div>
                  ),
                )}
              </div>

              {partyDraft.length > 0 && (
                <button
                  type="button"
                  onClick={() => setPartyDraft((prev) => [...prev, buildCurrentHeroInput()])}
                  className="inline-flex items-center gap-1 text-xs text-amber-300 hover:underline"
                >
                  <Plus className="h-3.5 w-3.5" />
                  Include current draft ({heroName}) in party
                </button>
              )}
            </div>
          </>
        )}

        {error && (
          <div className="rounded-lg border border-red-500/40 bg-red-950/60 px-3 py-2 text-xs text-red-200">
            {error}
          </div>
        )}
      </div>

      {/* Footer Nav */}
      <div className="mt-4 flex items-center justify-between">
        <button
          type="button"
          disabled={step === 0}
          onClick={() => setStep((s) => Math.max(0, s - 1))}
          className="inline-flex items-center gap-1 rounded-xl border border-obsidian-700 bg-obsidian-900 px-4 py-2 text-xs font-medium text-parchment-200 hover:bg-obsidian-800 disabled:opacity-40"
        >
          <ChevronLeft className="h-4 w-4" />
          Back
        </button>

        {step < STEPS.length - 1 ? (
          <button
            type="button"
            disabled={!canProceed}
            onClick={() => setStep((s) => Math.min(STEPS.length - 1, s + 1))}
            className="inline-flex items-center gap-1 rounded-xl bg-amber-500 px-5 py-2 text-xs font-semibold text-obsidian-950 hover:bg-amber-400 disabled:opacity-40"
          >
            Next: {STEPS[step + 1]}
            <ChevronRight className="h-4 w-4" />
          </button>
        ) : (
          <button
            type="button"
            disabled={submitting}
            onClick={handleEmbark}
            className="inline-flex items-center gap-2 rounded-xl bg-amber-500 px-6 py-2.5 text-sm font-bold text-obsidian-950 shadow-lg shadow-amber-500/20 hover:bg-amber-400 disabled:opacity-50"
          >
            <Swords className="h-4 w-4" />
            {submitting ? 'Forging World...' : 'Create Campaign & Embark'}
          </button>
        )}
      </div>
    </div>
  );
}

# Forge & Fable â€” Build Progress & Resume Context

## Current Status
- **Active Sub-Milestone:** `2B` (Ready to start)
- **Last Completed:** `2A` — `crates/rpg-llm` streaming `LlmProvider` with `CancellationToken` + `UsageStats`, `OpenAiCompatible` (cloud + Ollama SSE), 5-layer prompt stacking (`prompts/system_turn_template.md`), wired `src/stream_parser.rs`, retry-once JSON repair + raw-narrative fallback, and feature-gated `LocalLlamaCpp` / `MobileNpuBridge` stubs
- **Last Verified Gate:** `cargo test -p rpg-llm` (10 passed, 0 failed, 0 warnings) & `cargo test -p rpg-llm --all-features` (12 passed, 0 failed, 0 warnings)
- **Next Action:** Implement Sub-Milestone `2B` (`suggest_character_flavor()` + offline fallback, CR-clamped `generate_entity()`, and two-pass Map-Reduce `generate_chronicle()` with progress callback).

## Pre-Seeded Reference Files (Already in Workspace â€” Reuse, Do Not Reinvent)
- `.antigravityignore` â€” Workspace ignore rules
- `ANTIGRAVITY_MASTER_PROMPT.md` â€” Full project specification
- `crates/rpg-core/assets/personas.json` â€” 5 tuned `DmPersona` JSON presets (embed via `include_str!`)
- `crates/rpg-llm/src/stream_parser.rs` â€” Ready-to-wire `---STATE_JSON---` streaming state-machine parser + unit tests
- `crates/rpg-llm/prompts/system_turn_template.md` â€” 5-layer Milestone 2A system prompt template
- `src-tauri/assets/mobile_models.json` â€” Curated Top 3 mobile model catalog JSON for Milestone 5

## Workspace Snapshot & Locked Invariants
- **Crates:**
  1. `crates/rpg-core` â€” Pure Rust 5e SRD 5.1/5.2 (CC-BY-4.0) rules, combat state, `Difficulty`, `DmPersona`, `CrBudget`, RNG, `rusqlite` (`bundled`), append-only `game_events`, rewind, export/import, tiered memory, Codex, `custom_entities`, `world_chronicle`, `character_legacy`.
  2. `crates/rpg-llm` â€” `LlmProvider`, two-part streaming (`narrative` -> `---STATE_JSON---` -> JSON) with cancellation, `<player_intent>` wrapping, retry-once JSON repair, `UsageStats`, `OpenAiCompatible`, Chronicle Map-Reduce, Character/Entity generators, feature-gated local/mobile stubs.
  3. `src-tauri` + React/TS/Tailwind â€” Tauri v2 shell, `tauri::ipc::Channel` streaming, `SecretStore` trait (`keyring` on desktop, mobile Keystore/Keychain boundary), `app_data_dir()` DB path, modular visuals, wizards, tactile polish, mobile model downloader.
- **Hard Rules:** LLM never mutates HP/AC/gold/inventory/conditions directly; `Ironman` locks permadeath and disables rewind/regenerate; execute ONE sub-milestone per turn and stop after updating this file.

---

## Sub-Milestone Checklist

### Milestone 1: `crates/rpg-core`
- [x] **1A â€” Types, Combat State & Calculators**
  - `CharacterSheet` (Levels 1â€“5), `GameMode` (`Exploration` / `Combat` with initiative + Action/Bonus/Movement), `Condition` (`Prone`, `Poisoned`, `Stunned`, `Concentrating`, `Unconscious`), `Rest` (`ShortRest`/`LongRest`), `LevelUp` (L1â€“5 + L3 subclass), `Difficulty` (`Story`/`Adventurer`/`Heroic`/`Ironman`), `DmPersona` (load embedded `assets/personas.json` + sliders), modular item & scene enums, `AbilityMethod` (`StandardArray`/`PointBuy`/`Roll4d6DropLowest`), `CrBudget`, deterministic `rand` roller.
  - Gate: `cargo test -p rpg-core`
- [x] **1B — Bundled SQLite, Event Log, Rewind, Export & Meta-Layers**
  - `rusqlite` (`bundled`) opening explicit path (`app_data_dir()`), append-only `game_events` + replay + `rewind_last_turn()` (blocked on `Ironman`), tiered memory + Codex, `custom_entities` encounter pool, `world_chronicle`, `character_legacy`, `chunk_events_for_chronicle()`, and versioned `export_campaign_bundle()` / `import_campaign_bundle()`.
  - Gate: `cargo test -p rpg-core`

### Milestone 2: `crates/rpg-llm`
- [x] **2A — Streaming Provider, Delimited Parser & Retry**
  - `LlmProvider` with streaming + cancellation + `UsageStats`, `OpenAiCompatible` (cloud + Ollama), 5-layer prompt stacking using `prompts/system_turn_template.md`, wire `src/stream_parser.rs`, retry-once JSON repair + raw-narrative fallback, feature-gated `LocalLlamaCpp` / `MobileNpuBridge` stubs.
  - Gate: `cargo test -p rpg-llm`
- [ ] **2B â€” Generators & Chronicle Map-Reduce**
  - `suggest_character_flavor()` (+ offline fallback), `generate_entity()` (clamped by `CrBudget`), and `generate_chronicle()` two-pass Map-Reduce (beat extraction -> Markdown epilogue + ~300-token Continuity Seed JSON) with progress callback.
  - Gate: `cargo test -p rpg-llm`

### Milestone 3: `src-tauri` + Frontend Core UI
- [ ] **3A â€” IPC, Streaming Channels, `SecretStore` & DB Paths**
  - `app_data_dir()` DB init, `SecretStore` trait (`keyring` desktop + mobile plugin boundary), IPC commands + `tauri::ipc::Channel` streaming/cancel, rewind/regenerate (Ironman-locked), rest, level-up, export/import.
  - Gate: `cargo check`
- [ ] **3B â€” Core Play UI, Controls & Wizards**
  - Streaming Narrative Log + Stop Generating, Rewind/Regenerate, `quick_actions`, Rest buttons, Combat Tracker + Condition pills, Level-Up Modal, Character/Inventory/Codex drawer, Token Budget & Est. Cost meter, Settings + Export/Import, 5-Step Guided Character Wizard, Bestiary & NPC Forge tab, Chronicle & Legacy tab.
- [ ] **3C â€” Modular Visuals**
  - `ItemRenderer` (layered weapon/armor SVG/Canvas + elemental/rarity glow shaders) and 3-layer `SceneBackdrop` (biome plates, CSS lighting/mood grading, Canvas/PixiJS weather particles).
  - Gate: Tauri dev app runs multi-turn encounter with persistent saves and modular visuals.

### Milestone 4: Tactile Polish & Optional Local AI Art
- [ ] **4 â€” 3D Dice, Audio & Hybrid AI Art**
  - WebGL 3D Dice Tray synced to `rpg-core` RNG, Howler.js/Web Audio SFX + biome ambience, optional async ComfyUI/Forge or BYOK image hook with SQLite prompt-hash PNG cache.

### Milestone 5: Mobile Readiness & On-Device Model Downloader
- [ ] **5 â€” Mobile Targets, Hardware Profiler & Resumable Downloader**
  - Tauri v2 Android/iOS config + narrow-screen polish, mobile `SecretStore` plugin wiring, RAM/SoC/storage Hardware Profiler loading `src-tauri/assets/mobile_models.json` ("Top 3 Recommended"), and resumable `Range` + `sha2` downloader behind native mobile plugin boundaries.

---

## Session Handoff Log (Keep to 3â€“5 Lines Per Turn)
- **Init:** Workspace bootstrapped via `bootstrap-forge-and-fable.ps1` with `.antigravityignore`, `PROGRESS.md`, `personas.json`, `stream_parser.rs`, `system_turn_template.md`, and `mobile_models.json`. Ready for Sub-Milestone 1A plan.
- **1A Completed:** Created `Cargo.toml`, `crates/rpg-core/Cargo.toml`, and pure-Rust modules `src/{lib,dice,conditions,difficulty,persona,visuals,cr_budget,character,combat,progression}.rs` (embedding `assets/personas.json` and matching `system_turn_template.md` snake_case enums). Verified with `cargo test -p rpg-core --offline` (8/8 passing, 0 warnings). Next: Sub-Milestone **1B** (SQLite persistence, append-only event log, rewind, meta-layers & export/import).
- **1B Completed:** Added bundled `rusqlite` (`0.32`) and implemented `crates/rpg-core/src/{events,memory,meta,storage,bundle}.rs` (explicit-path SQLite with WAL + append-only `game_events` trigger, deterministic replay + `rewind_last_turn()` locked on `Ironman`, tiered memory + Codex, CR-clamped `custom_entities` pool, `world_chronicle`, `character_legacy`, `chunk_events_for_chronicle()`, and versioned `export_campaign_bundle()` / `import_campaign_bundle()`). Verified with `cargo test -p rpg-core` (12/12 passing, 0 warnings). Next: Sub-Milestone **2A** (`crates/rpg-llm`).
- **2A Completed:** Registered `crates/rpg-llm` in workspace `Cargo.toml` and implemented `src/{lib,error,types,provider,prompt,turn}.rs` + `src/providers/{mod,openai_compat,local_llama,mobile_npu}.rs`, reusing pre-seeded `src/stream_parser.rs` and `prompts/system_turn_template.md` verbatim. Includes `CancellationToken`, `UsageStats` + cost estimation, OpenAI/Ollama SSE streaming, `<player_intent>` breakout sanitization, retry-once JSON repair + raw-narrative fallback, and `--features local-llama,mobile-npu` stubs. Verified with `cargo test -p rpg-llm` (10/10 passing) and `cargo test -p rpg-llm --all-features` (12/12 passing, 0 warnings). Next: Sub-Milestone **2B** (Generators & Chronicle Map-Reduce).
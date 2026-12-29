# Project: Forge & Fable â€” Cross-Platform BYOK + Local AI D&D RPG

Act as a senior Rust + Tauri v2 architect. We are building an Everweave-style AI tabletop RPG based on the **D&D 5e SRD 5.1/5.2 (CC-BY-4.0)**â€”no proprietary WotC IP. A deterministic Rust backend enforces all rules, combat state, math, dice RNG, difficulty scaling, CR balance, and persistence, while swappable LLMs (cloud BYOK APIs, local Ollama, and optional on-device mobile models) handle narrative, dialogue, and scene direction.

## Quota-Safe & Execution Rules (READ FIRST)
- **One Sub-Milestone Per Turn:** Never scaffold multiple milestones at once. Complete ONLY the single sub-milestone I ask for, run `cargo check` / `cargo test` on just that crate, update `PROGRESS.md` with exact completed files + next step, and **STOP**.
- **Use Pre-Seeded Assets:** `crates/rpg-core/assets/personas.json`, `crates/rpg-llm/src/stream_parser.rs`, `crates/rpg-llm/prompts/system_turn_template.md`, and `src-tauri/assets/mobile_models.json` are already in the workspace. Wire them directly rather than rewriting from scratch.
- **No Unsolicited Rewrites:** Do not scan or rewrite untouched crates. Use targeted file reads and edits.
- **Fresh-Chat Resume:** Keep `PROGRESS.md` concise so a new conversation can resume from any sub-milestone without re-reading the whole codebase.
- **First Action:** Read `PROGRESS.md`, verify `.antigravityignore` is present, and propose the **Sub-Milestone 1A** Implementation Plan artifact ONLY. Wait for my approval before writing code.

## Global Architecture
1. `crates/rpg-core` â€” Pure Rust (zero UI/LLM deps). 5e SRD rules, explicit `Exploration`/`Combat` state machine, conditions, rest & level-up rules, `Difficulty` multipliers, `DmPersona` profiles, `CrBudget` validator, character calculators, RNG dice roller, `rusqlite` (`bundled` feature) with **append-only event log**, rewind support, cross-device save bundle export/import, tiered memory, Codex, `world_chronicle`, `character_legacy`, and `custom_entities` pool.
2. `crates/rpg-llm` â€” `trait LlmProvider`, two-part delimited streaming (`narrative` -> `---STATE_JSON---` -> compact JSON) with cancellation support, `serde` + `schemars` JSON contracts, untrusted `<player_intent>` prompt wrapper, validation/retry middleware, token/cost usage tracking, `OpenAiCompatible` (OpenAI, Gemini, OpenRouter, Ollama), Chronicle Map-Reduce pipeline, Character/Entity flavor generators, and feature-gated stubs for `LocalLlamaCpp` and `MobileNpuBridge`.
3. `src-tauri` + React/TS/Tailwind frontend â€” Tauri v2 shell, `tauri::ipc::Channel` live text streaming + abort control, `SecretStore` trait abstraction for API keys (desktop `keyring`, mobile Keystore/Keychain plugin boundary), `app_data_dir()` DB path resolution, responsive dark-fantasy UI, 5-step Guided Character Wizard, Bestiary & NPC Forge, Chronicle tab, modular SVG/Canvas `ItemRenderer`, 3-layer `SceneBackdrop`, 3D dice tray, ambient audio, optional ComfyUI/API image hook, and mobile hardware profiler / resumable model downloader.

## Core Design Guardrails
- **Strict Adjudication:** The LLM never mutates HP, AC, gold, inventory, conditions, or roll outcomes. All player input is wrapped in `<player_intent>...</player_intent>` as untrusted *attempts*. State changes occur strictly via validated, clamped tool calls committed to the append-only `game_events` table.
- **Responsive Streaming:** Turns stream plain narrative text immediately over `tauri::ipc::Channel`, followed by `---STATE_JSON---` and the structured payload, so local 4Bâ€“8B models never leave the UI blank waiting on a full JSON blob.
- **Dual-Mode Graphics:** Default to 100% offline modular visuals (layered weapon/armor parts + attribute-driven elemental glow shaders + reusable biome plates with CSS lighting/weather particles). Optional async AI scene art toggle with SQLite PNG caching.

Follow the phased sub-milestone checklist in `PROGRESS.md` strictly one sub-milestone at a time.
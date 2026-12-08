# Roadmap

Goal: grow **Starling Mods** into a small, polished catalog of **3–5 well-tested mods** across native gameplay mechanics and no-compile content before expanding further. Every shipped mod must be reproducible, localized (`en_us` + `ar_sa`), documented, and verified on a real Android phone.

## Current status

| Mod | ID | Type | Version | State |
| --- | --- | :---: | :---: | --- |
| [Infinite Villager Trades](../mods/infinite_trades/README.md) | `infinite_trades` | ⚙️ Native | `0.1.0` | ✅ Published &amp; verified in-game on Preview 8 |
| Workshop CLI, catalog &amp; CI | `tools/smod.py` | 🧰 Tooling | — | ✅ Active (stdlib-only, automated tests + Mods CI) |
| [Schematic toolkit — Stage 1](SCHEMATICS.md) | `schem-core` · `schem-cli` · `tools/schem.py` | 🧱 Schematics | `0.2.0` | ✅ Core, `schem.plan.v1`, std-only `inflate`, real-sample golden &amp; 3-way byte-parity CI |
| [Litematica for Starling](../mods/schem_planner/README.md) (unofficial port) | `schem_planner` | ⚙️ Native | `0.3.4` | 🧪 Experimental (v0.2.1 Compile v2 + v0.3.2 import / hologram / HUD exercised on Android ARM64; v0.3.3 Easy Place + v0.3.4 Litematica for Starling rename &amp; `/litematica` alias packaged &amp; host-SDK CI-gated, Easy Place awaiting on-device check) |

## Planned mods

Exact hook signatures and event semantics are checked against the pinned Sunrise SDK before implementation.

### 1. Veinminer &amp; Timber (`veinminer_timber`) — ⚙️ Native · Planned

- Bounded flood-fill over matching ore veins / connected logs with conservative default caps and a hard ceiling.
- Respects tool requirements, survival durability &amp; breaking, Creative mode, and event cancellation by other mods.
- Separate live toggles for ores vs. trees, max blocks per action, and durability handling; localized feedback when capped.
- Engineering checks: `break_block` / `block_drops` / `damage_item` semantics, visited-set deduplication, no per-tick scanning, pure planner unit tests (caps, connectivity, tool gating).

### 2. Harvest &amp; Care (`harvest_care`) — ⚙️ Native · Planned

- Right-click / tap a fully grown crop to harvest vanilla-style drops and replant while consuming one seed item unless in Creative.
- Optional farmland trample prevention; per-crop-family toggles where applicable.
- Engineering checks: `block_use_item_on` / `block_use_without_item` / `crop_grow` / `farmland_trample`, correct return values so normal use continues when the crop is immature, no duplicated drops.

### 3. Gravestones (`gravestones`) — ⚙️ Native · Planned

- Places a safe recovery container at (or near) the death position and sends localized coordinates.
- Protects against void / out-of-bounds placement, replaces nothing important, handles full/double inventories and item entities, and includes an owner/admin recovery command for edge cases.
- Configurable XP handling and keep-inventory interaction; clear single-player &amp; LAN behavior.

### 4. Deco / Food content pack — 📦 Content · Planned

- Original 16×16 pixel-art textures, blocks or foods, recipes, loot tables, mineable tags, creative tab entries, and EN/AR names.
- Ships with **zero Compile requirement** so non-ARM64 players can use it too.

## Schematic build-planner track (Litematica-inspired, fair-play)

Adapted from the MIT-licensed [Horizonmatica](https://github.com/horizon-rust/horizonmatica) / Horizon Litematica port with attribution to **masa**, **Sakura-Ryoko**, **aleksilassila**, and **keksi2k**; no LGPL Fabric code or assets are copied. Details: **[docs/SCHEMATICS.md](SCHEMATICS.md)**.

- [x] **Stage 1 — Core &amp; reports:** `schem-core` + `schem-cli` + stdlib `schem.py`, `.litematic` v1–v7 straddling bit arrays, Sponge v1–v3, structure `.nbt`, MCEdit table (including upstream indentation fix), stacks/shulkers/double-chests &amp; per-Y reports, real-sample golden + cross-checked CI. Auto-printer omitted.
- [x] **Stage 2 — Preview 8 native `.smod` (code &amp; packaging):** [`schem_planner`](../mods/schem_planner/README.md) v0.2.0 ([Arabic guide](../mods/schem_planner/README_AR.md)) with safe `mod_api` only, std-only RFC 1950/1951/1952 `inflate` (zero external mod crates), live `26.3` item/stack-size/hover-name resolution, `Total / Carried / To gather` shulker math, origin / rotation / mirror / `LayerMode`, touch chat controls, personal EN/AR sidebar + action bar, bounded layer probe + O(1) `block_changed` deltas, atomic per-player TSV restore, `schem.plan.v1` export, [`sync_schem_core.py --check`](../tools/sync_schem_core.py) in CI, and documented Android SAF/shared-storage import.
- [ ] **Stage 3 — On-device verification &amp; verifier polish:** Compile v2 on Android ARM64 confirmed for v0.2.1 (`7d27e083…`); remaining: full Survival/Creative build pass + v0.3.3–v0.3.4 Easy Place / Controls / transactional auto-place &amp; wrong-block replacement on-device check, stress-testing large layers, promoting out of `experimental`, and optional bounded five-state tallies without per-tick full-volume scans.
- [x] **Stage 4 — Hologram (`schem_planner` v0.3.0):** public Sunrise `mod_api` only (no mixins or fragile internals): true block-state translucent `ModelInstance` copies via `submit_custom_geometry`, five-color Litematica verifier shells (`classify_power` property semantics + region-precedence `Extra`), placement/layer/RGB-origin guide lines, `/schemholo` client diagnostics, live Hologram settings, optional typed `schem_planner:holo` sync (mutex-only receive callback, lock-free `send`, coalesced block/chunk invalidation), `16³` section cache with strict per-tick extraction and per-frame draw budgets, and **zero** world/file reads in the render hook.
- [x] **Stage 5 — Readability, ground alignment, Controls &amp; fair auto-place (`schem_planner` v0.3.1):** `Models` / `Balanced` (default) / `Full` tint with equal-status shared shell-face culling and `44/76` `Full`-missing alpha; single-floor `Layer` ring (default) / `Off` / `Box`; feet-`Y` `here` &amp; `~±N` layers + `[At feet]` / `[On ground]` (`ground_origin_y` accounts for empty bottom layers); one-screen de-recursed `/schem` ≡ `/schem holo` panel + compact ≤ 15-line HUD separating `Layer Y=…` from `Items: <scope>`; 13 rebindable Controls + `/schemkeys` + closed rate-limited `schem_planner:control` v1; opt-in (default OFF per player, never persisted) Survival-fair auto-placer consuming only pristine real items within vanilla reach via one atomic `host.transaction` per block; 339 EN/AR keys, 58 mod unit tests.
- [x] **Stage 5 follow-up — Wrong-block replacement &amp; flicker-free hologram (`schem_planner` v0.3.2):** `auto_replace_wrong` Setting (**On** by default) + `/schem auto replace [on|off|toggle|default]` + `/schem auto` state/buttons replaces red wrong blocks and orange wrong states from pristine carried items even with an empty hand; Survival accumulates integer-millionth `destroy_progress` per tick (cracks `0..=9`, ≤ 600 ticks), switches/restores a harvesting hotbar slot only when needed (never overriding manual slot input, `NeedsTool` instead of losing drops), checks `block_interaction_range` reach, border, hardness ≥ 0, non-block-entity, `break_canceled` &amp; `place_canceled`, then `destroy_block(pos, true)` + neighbour-shape refit + atomic `commit_one`; Creative keeps a 5-tick break delay. Hologram no-blink: no post-place `request_holo_full`, dirty-first rebuilds, stale-while-revalidate `submit`, 30-tick local echo suppression on remote clients and next-tick ≤ 8-position flushes for integrated worlds; compact sidebar width caps keep the centered title clear of top-right touch keys; 353 EN/AR keys, 66 mod unit tests.
- [x] **Stage 6 — One-click Easy Place (`schem_planner` v0.3.3):** Litematica-style `easyPlaceMode` / `easyPlaceFirst` / `easyPlaceHoldEnabled` inside the fair-play boundary — per-session opt-in **OFF** by default (`easy_place_allow` On, `easy_place_default` Off, `easy_place_hold` On under Auto-place settings), `/schem easy [on|off|toggle|default|status]`, `[Easy: …]` in `/schem` + `/schem auto`, and appended Controls row `14` `toggle_easy` over `schem_planner:control` v2 (`1..=13` stable; `easy_place` alias moved off `toggle_auto`). Client `interaction_key_mapping_triggered` (Use + main hand, touch Place included) runs `easy_core::trace_ray` (≤ 24 steps, ≤ `min(6.0, reach + 0.5)`, crosshair stop + support-face/replaceable fallback) over `HoloSync` v3 + `SectionPlan::slot_at` + `classify_with == Missing`, releases `ClientHolo` before `ToServer::send` on optional `schem_planner:easy` v1, and cancels Use (`swing_hand = false`) only when negotiated + target found (+ hold/rate gating) and accepted. Server `handle_request` checks policy/opt-in/≥2t pacing/`load_id`/dimension/visible layer under `Store`, drops the guard, enforces `min(auto_reach, block_interaction_range)` + `aim_consistent` + live `Missing` (`Wrong` → `PlacePause::WrongPresent`, never broken), then reuses extracted `auto_place::place_missing_candidate` → `commit_one` for the exact schematic `BlockState` with preferred clicked support, pristine stacks (empty hand OK), targeted `mark_holo_pos` and 40-tick-throttled action-bar refusals; `holo_sig` mixes the v3 Easy fields while `same_geometry` ignores them (zero blink); 368 EN/AR keys, 76 mod unit tests, 37 tooling tests; `schem-core` `0.2.0` and `infinite_trades` (`de96fd80…`) unchanged.
- [x] **Public naming — Litematica for Starling (`schem_planner` v0.3.4):** display name **Litematica for Starling** (clearly marked *unofficial Starling port inspired by Litematica — not affiliated with masa*), `LM` icon, EN/AR category + help/keys/policy headers updated, `msg.help_brand` (**369** paired keys), and `commands::alias_usage` mirroring every `/schem …` usage as **`/litematica …`** at permission level 0 while keeping `id = schem_planner`, `schem_planner:holo` v3 / `control` v2 / `easy` v1, saved state and `/schem` chat buttons stable for in-place upgrades over v0.3.1–v0.3.3 (**77** mod unit tests, **38** tooling tests).

## Design guardrails

- **No client cheats:** no X-ray, reach/flight/aura exploits, client-side block printers, reach extension, anti-cheat bypasses, item fabrication or hidden multiplayer advantages. Material lists and Litematica-style holograms are pure planning aids; `schem_planner`'s optional auto-placer is off by default per player, spends real pristine carried items within vanilla reach (empty hand OK), and commits each placement + item cost in one server-journalled transaction subject to world border, game mode, survival, region protection and mod vetoes; its default-On wrong-block replacement digs at real vanilla `destroy_progress` with harvest-tool/drop preservation and break/place veto checks, and never breaks block entities, unbreakable blocks or schematic air cells.
- **Phone-first performance:** prefer event hooks over `tick`/`frame`; cap work per invocation; no I/O or network calls in gameplay hooks.
- **Original code &amp; attribution:** implement from scratch against `mod_api`; credit inspirations and verify license compatibility before adapting any third-party assets or code.
- **Reversible settings:** gameplay-affecting features default to conservative limits and expose localized toggles.

## Workshop milestones

- [x] Multi-mod `mods/<id>/` layout and `starling.json` target pin
- [x] `smod.py`: `new`, `list`, `check`, `build`, `icon`, `pin`, `catalog` (+ `--check`)
- [x] Deterministic `dist/*.smod`, `dist/mods.json`, `MODS.md`, README catalog block
- [x] Automated tooling tests, English issue forms, PR checklist, Mods CI
- [x] Merge workshop baseline to `main` and switch `download_branch` / badge to `main`
- [ ] Publish &amp; phone-verify mod #2 and #3, each with screenshots / short clip
- [ ] Ship one no-compile content mod with original pixel art
- [ ] **Sunrise registry readiness (optional):** add `page.toml` + screenshots per package, commit matching `Cargo.lock` for native mods, add the shared registry release workflow caller (`<id>/v<version>` tags), then register the public repository once at `playsunrise.net/mods` / `sunrise-org/sunrise-mods`

Have a request or want to help? Open a **[mod idea](https://github.com/markosbin4u/Mod-starling-/issues/new?template=mod_idea.yml)**.

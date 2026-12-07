# Roadmap

Goal: grow **Starling Mods** into a small, polished catalog of **3–5 well-tested mods** across native gameplay mechanics and no-compile content before expanding further. Every shipped mod must be reproducible, localized (`en_us` + `ar_sa`), documented, and verified on a real Android phone.

## Current status

| Mod | ID | Type | Version | State |
| --- | --- | :---: | :---: | --- |
| [Infinite Villager Trades](../mods/infinite_trades/README.md) | `infinite_trades` | ⚙️ Native | `0.1.0` | ✅ Published &amp; verified in-game on Preview 8 |
| Workshop CLI, catalog &amp; CI | `tools/smod.py` | 🧰 Tooling | — | ✅ Active (stdlib-only, automated tests + Mods CI) |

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

## Design guardrails

- **No client cheats:** no X-ray, reach/flight/aura exploits, anti-cheat bypasses, or hidden multiplayer advantages. World-side mechanics state their balance cost up front.
- **Phone-first performance:** prefer event hooks over `tick`/`frame`; cap work per invocation; no I/O or network calls in gameplay hooks.
- **Original code &amp; attribution:** implement from scratch against `mod_api`; credit inspirations and verify license compatibility before adapting any third-party assets or code.
- **Reversible settings:** gameplay-affecting features default to conservative limits and expose localized toggles.

## Workshop milestones

- [x] Multi-mod `mods/<id>/` layout and `starling.json` target pin
- [x] `smod.py`: `new`, `list`, `check`, `build`, `icon`, `pin`, `catalog` (+ `--check`)
- [x] Deterministic `dist/*.smod`, `dist/mods.json`, `MODS.md`, README catalog block
- [x] Automated tooling tests, English issue forms, PR checklist, Mods CI
- [ ] Merge workshop baseline to `main` and switch `download_branch` / badge to `main`
- [ ] Publish &amp; phone-verify mod #2 and #3, each with screenshots / short clip
- [ ] Ship one no-compile content mod with original pixel art
- [ ] **Sunrise registry readiness (optional):** add `page.toml` + screenshots per package, commit matching `Cargo.lock` for native mods, add the shared registry release workflow caller (`<id>/v<version>` tags), then register the public repository once at `playsunrise.net/mods` / `sunrise-org/sunrise-mods`

Have a request or want to help? Open a **[mod idea](https://github.com/markosbin4u/Mod-starling-/issues/new?template=mod_idea.yml)**.

# Schematic toolkit (Litematica-inspired build planning for Starling)

This toolkit brings Litematica-inspired, **non-cheat** build planning to **Starling Preview** (Minecraft: Java Edition `26.3` on Android): load a schematic, count exactly what it needs, convert counts into **stacks → shulker boxes → double chests**, break non-air blocks down **per Y layer**, follow a touch-first in-game layer guide, and convert supported formats into a clean `.litematic` v7 file.

- **Stage 1 — Rust:** [`rust/schem-core`](../rust/schem-core/README.md) library + [`rust/schem-cli`](../rust/README.md) binary (`std` + pure-Rust `flate2` by default, or `--no-default-features` with safe-Rust `inflate` for gzip/zlib/raw NBT; `#![forbid(unsafe_code)]`; no game or rendering dependencies).
- **Stage 1 — Python:** [`tools/schem.py`](../tools/schem.py) CLI using **only the Python 3.11+ standard library** (including NBT, gzip/zlib, bit arrays, all four readers, and the v7 writer).
- **Stage 2 / 4 / 5 — In-game mod:** [`mods/schem_planner`](../mods/schem_planner/README.md) ([Arabic guide](../mods/schem_planner/README_AR.md)) **v0.5.0** — titled **Litematica** (*unofficial Starling port inspired by Litematica, not affiliated with masa*; formerly *Schematic Build Planner*) — a native `.smod` that syncs `schem-core` in-tree, maps states through the live `26.3` item registry & stack sizes, renders flicker-free true-colour holograms with Balanced five-color verification and a single-layer floor ring, aligns at feet or on ground, shows a short-row `/litematica` (`/schem`) touch panel + compact EN/AR ≤ 15-line HUD (`Y=…`, one `Need` + shulker row, plain `have/total` items), offers rebindable Controls (`/schemkeys`), default-ON **Easy Place** one-click exact-state placement on aimed ghosts (`/schem easy off` opts out per session; `/schem easy hold` toggles hold), and an opt-in default-OFF Survival-fair transactional auto-placer with default-ON fair wrong-block replacement (`/schem auto replace`), persists placements per player (never auto-place state), and exports **`schem.plan.v1`** plans. Since **v0.5.0** it also works on a server that does **not** run the mod: `/schemlocal` reads a file from the player's own `config/schematics/` and draws the ghost on the client alone (Easy Place forced off, no packets, no world writes), so the build can be followed by hand.
- **Shared contract:** `schem-cli` (`flate2` and `--pure-inflate`) and `tools/schem.py` emit canonical **`schem.report.v1`** JSON checked **byte-for-byte** against each other in [Schematics CI](https://github.com/markosbin4u/Mod-starling-/actions/workflows/schematics.yml).
- **Fair-play boundary:** the client-driven **`printer` planner is deliberately excluded** from `schem-core` and no client world-mutation packets or world-edit commands are used. The optional in-game placer is **opt-in (OFF per player, never saved)** and runs entirely on the server: real pristine carried items only (empty main hand OK), vanilla reach / game-mode / build / border / survival / obstruction / protection / mod-veto checks, and **one rollback-safe `host.transaction` per placement** (`place_block` + exact stack shrink). v0.3.2's **Replace wrong blocks** (Settings default **On**, `/schem auto replace`) never instant-breaks Survival blocks: it accumulates `player.destroy_progress` per tick in integer millionths (≤ 600 ticks) with `0..=9` cracks, temporarily selects/restores a harvesting hotbar slot when `requires_correct_tool` holds (pausing with `NeedsTool` instead of losing drops), gates on `destroy_speed >= 0`, non-block-entity, `block_interaction_range` reach, `break_canceled` and `place_canceled`, then calls `player.destroy_block(pos, true)` before re-fitting neighbour shapes and placing atomically; Creative observes the 5-tick break delay. v0.3.3's **Easy Place** uses the same boundary (default **ON** per session since v0.3.6, policy-gated, `/schem easy off` opt-out): the client only proposes `{pos, face, load_id}` over optional `schem_planner:easy` v1 and cancels its own Use click solely after an accepted send; the server re-checks identity, layer, dimension, reach + look direction and live `Missing` state, then places the exact schematic `BlockState` through the shared `place_missing_candidate` → `commit_one` transaction and **never** breaks wrong blocks on a click.

## Quick start

```bash
# Human-readable Markdown: summary + materials (stacks / shulkers / double chests) + layers
python3 tools/schem.py report path/to/build.litematic

# Save JSON + Markdown + spreadsheet TSV side by side
python3 tools/schem.py report path/to/build.litematic \
  --out-json build.json --out-md build.md --out-tsv build.tsv

# Canonical JSON on stdout (identical to `schem-cli report ... --json`)
python3 tools/schem.py report path/to/build.litematic --json

# Exclude water/lava buckets, or skip the per-Y scan
python3 tools/schem.py report path/to/build.litematic --no-fluids --no-layers

# One-screen header summary, per-Y table, or lossless conversion to .litematic v7
python3 tools/schem.py inspect path/to/build.schem
python3 tools/schem.py layers path/to/build.litematic
python3 tools/schem.py roundtrip path/to/build.schem /tmp/build.litematic
```

With a stable Rust toolchain (edition 2024 / `let`-chains support):

```bash
cd rust
cargo test --locked --workspace --all-targets
cargo test --locked -p schem-core --no-default-features --all-targets   # safe-Rust inflate backend
cargo run -p schem-cli -- report ../path/to/build.litematic --json
cargo run -p schem-cli -- report ../path/to/build.litematic --json --pure-inflate
cargo run -p schem-cli -- inspect ../path/to/build.schem
cargo run -p schem-cli -- roundtrip ../path/to/build.schem /tmp/build.litematic
```

`--pure-inflate` exercises the same std-only RFC 1950 / 1951 / 1952 decoder (`schem_core::inflate`) used by the Android `.smod`, where `flate2` cannot be fetched by Compile v2.

## Supported formats &amp; edge cases

Detection uses **NBT structure**, not the file extension ([`formats::detect`](../rust/schem-core/src/lib.rs) / `schem.detect_format`). Both gzip-wrapped, zlib-wrapped (RFC 1950), and uncompressed big-endian NBT are accepted.

| Format | Detection | Reader details |
| --- | --- | --- |
| **Litematica `.litematic` v1–v7** | Root has `Regions` | `Metadata` (`Name`, `Author`, `Description`, timestamps), multi-region `Position` / `Size`, negative `Size` components computed in wide integers with `±MAX_REL` / `MAX_VOLUME` bounds, `BlockStatePalette` + `Properties`, `TileEntities`, `Entities` count, v7 `SubVersion 1` writer |
| **Sponge `.schem` v1–v3** | `Blocks` compound + `Width` (v3), or `Palette` + `BlockData` (v1/v2); optional `Schematic` wrapper | Unsigned `Short` dimensions, unsigned LEB128 varints (multi-byte indices such as `128`, shift limit `35`), air normalized to palette index `0`, `Blocks.Palette`/`Blocks.Data` in v3, `Metadata.Name`/`Author`, `DataVersion` default `1519` for v1 |
| **Vanilla structure `.nbt`** | `blocks` + `size` | `palette` or first entry of `palettes`, out-of-range cells ignored, **unlisted cells default to `structure_void`** (not air) so they are neither required nor cleared, per-block `nbt` kept as block entities, `DataVersion` default `1343` |
| **MCEdit `.schematic` (1.12)** | `Blocks` is `TAG_Byte_Array` | `Blocks` + `Data` + `AddBlocks` high nibbles → 1,695-row 1.13 flattening table; neighbor fixups for door halves (facing/open up, hinge/powered down), double-chest `type`, snowy grass/podzol/mycelium, tall plants; `TileEntities` recolor beds (`color`) &amp; banners (`Base`) and resolve skull kinds/rotation (`%%FILTER_ME%%` sentinel); `DataVersion` `1450` |

### Why straddling bit arrays matter

Litematica's `LitematicaBitArray` packs fixed-width palette indices **LSB-first across consecutive `u64` longs**, so an entry may straddle two longs — unlike modern vanilla chunk palettes padded per long.

- Width: `bits = max(2, ceil(log2(palette_len)))` (`288` states → **9 bits**).
- Required longs: **`ceil(volume × bits / 64)`**.
- For `64,155` cells at 9 bits: **`ceil(577,395 / 64) = 9,022` longs** — not `ceil(64,155 / floor(64/9)) = 9,165`. Entry `7` starts at bit `63` and spans longs `0..1`.
- Python tests compare `pack_indices` / `unpack_indices` against an independent arbitrary-precision integer bitstream model across widths `2..16`, `31`, `32` and lengths crossing every word boundary.

## Material &amp; container rules

Material logic mirrors `schem-core::materials` plus the Horizon port's offline `item_for` fallback:

| Rule | Behavior |
| --- | --- |
| Air &amp; structure void | Excluded from both `blocks` and `materials` (`air`, `cave_air`, `void_air`, `structure_void`) |
| Double slabs | `*_slab[type=double]` → **2** items |
| Multi-count states | `snow[layers]`, `sea_pickle[pickles]`, `turtle_egg`/`sniffer_egg[eggs]`, `pink_petals`/`wildflowers[flower_amount]`, `leaf_litter[segment_amount]`, `*candle[candles]` |
| Multiface blocks | `glow_lichen`, `sculk_vein`, `resin_clump` → `max(1, number of true face properties)` |
| Placed-with-other-part | `[half=upper]` (doors, tall grass/flowers, small dripleaf) and `*_bed[part=head]` → **0** extra items |
| Technical / non-item blocks | `piston_head`, `moving_piston`, portals/gateway, fire/soul fire, `bubble_column`, `frosted_ice` → **0** |
| Crops &amp; stems | `planted_by`: wheat→`wheat_seeds`, carrots→`carrot`, potatoes→`potato`, beetroots→`beetroot_seeds`, melon/pumpkin stems→seeds, cave vines→`glow_berries`, sweet berry bush→`sweet_berries`, bamboo sapling→`bamboo`, kelp/vine plants→base plant, etc. |
| Fluids | `water` → `water_bucket`, `lava` → `lava_bucket` (included by default; `--no-fluids` omits them) |

Container equivalents use an explicit **64-per-slot baseline** (`stack_size: 64` is included on every row):

- **Stacks + remainder:** `count // 64` and `count % 64`.
- **Shulker boxes:** `ceil(count / (27 × 64))` = `ceil(count / 1,728)` per item.
- **Double chests:** `ceil(count / (54 × 64))` = `ceil(count / 3,456)` per item.

Non-64-stack items (ender pearls, snowballs, signs, buckets, tools, etc.) take more slots in-game; Stage 2 resolves live item stack limits from the game registry alongside wall/torch item variants that differ from their block ID. `state_totals` (exact block-state strings with sorted properties) is independent of item resolution.

### Canonical JSON determinism

- Top-level and nested object keys are sorted (Rust `BTreeMap` ↔ Python `sort_keys=True`), compact separators, UTF-8 without ASCII escaping, integer counts only.
- `state_totals` sorts by `(-count, state)`; `materials` by `(-count, item)`; `regions` by `name`; `layers` by schematic `y` (`region.min.y + local_y`).
- Multi-region counts sum region histograms (overlapping regions are not deduplicated in the offline report; in-game `Placement::wanted_ref` applies Litematica's region/air precedence during world verification).

## Verification &amp; tests

| Layer | Coverage | Where it runs |
| --- | --- | --- |
| Rust unit + regression | **68 `#[test]` cases** in `schem-core`: upstream area/bitarray/NBT/formats/materials/placement/transform/verify tests, straddling 288-state v7 report, zlib NBT parity, canonical JSON stability, 1,695-row legacy-table integrity, **10 `inflate` tests** (deterministic Python-`zlib` vectors, stored/fixed/dynamic blocks, gzip, distance copy, truncation &amp; corruption), **9 `plan` tests** (multi-region overlap, gather stacks/shulkers, `schem.plan.v1` exports, TSV state roundtrip), and 5 sample-gated golden tests | `cargo test --locked --workspace --all-targets` **and** `--no-default-features` in Schematics CI |
| Rust lints | `cargo clippy --locked --workspace --all-targets -- -D warnings`, plus `schem-core --no-default-features` and a staged copy of `mods/schem_planner/src/schem_core` tested &amp; linted `--offline` outside the repository | Schematics CI |
| Python stdlib suite | **28 tests**: NBT widths/MUTF-8/truncation, independent big-int bitarray model, material &amp; container edge cases, all **8 fixtures** (incl. RFC 1950 zlib `.schem` &amp; raw `.nbt`), cell-exact roundtrips, legacy TSV↔Rust `TABLE` sync, `ci_annotate`, workflow pure-inflate/vendored gates, CLI | Local + `python-tool` + cross-check job |
| Cross-backend &amp; cross-language parity | Canonical JSON compared **byte-for-byte** across **8 fixtures × 3 option sets** (`default`, `--no-fluids`, `--no-layers`) for **`schem-cli` (flate2) == `schem-cli --pure-inflate` == `schem.py`**; CI also `cmp`s both backends on the real sample and uploaded example reports when present | Schematics CI (`SCHEM_REQUIRE_RUST=1`) |
| Mod-side gates | **66 Rust unit tests** in `mods/schem_planner/src` (`lib` 2, `text` 2, `commands` 8, `session` 9, `holo_core` 17, `holo` 10, `auto_core` 11, `auto_place` 4, `controls` 3: feet-relative layers & stale anchors, tint/frame parsing & control rate limit, alpha/ARGB ratios & `draws_status_overlay`, status shell culling, `HoloSync` v2 validation & guide ring, `PlaceCost` / `AutoState` anti-flap & re-notify, AABB + centre reach, border & rank order, hotbar→offhand→main pristine multi-unit consumption, ground alignment with empty bottom layers, rotating window, bottom-up `active_layers`, companion cells, `PlayerWorldRefusal` mapping, key/modifier normalizers) + **`SchemPlannerGateTests`** &amp; **`RepoDocsTests`** in `tools/test_tooling.py` (vendored sync &amp; zero external deps, `/schem` trie + buttons, world-mutation entry lint, EN/AR `trN` `%s` arity &amp; orphan keys across **353** keys, `choice_sizes` incl. `holo_tint` / `holo_frame`, v0.3.2 manifest &amp; EN/AR guide contract, and hologram hot-path / `Wire` / lock-order checks); `sync_schem_core.py --check` runs in **both** workflows | Mods CI (`native-sdk-check` host check + test + Clippy) + Schematics CI |
| Real-world sample | `mansin-medieval-ub7ndx24.litematic` checked against recorded digest + aggregate golden + `Metadata.TotalBlocks` + full 64,155-cell roundtrip; byte-identical Rust `flate2`/`--pure-inflate`/Python check also runs when `SCHEM_SAMPLE` / `fixtures/local/` is mounted | Verified locally; opt-in path in CI |

### Real sample: `mansin-medieval-ub7ndx24.litematic`

User-supplied test build by **`ImBlueMoonMc`** (`23,387` bytes, SHA-256 `9b8e04ccc0702cc086b9e9b3d846e512c18e6a2beef7bbe90868fcbb3e038819`). The build file itself is **not redistributed in Git**; only its digest and aggregate expectations live in [`tools/data/golden/mansin-medieval.golden.json`](../tools/data/golden/mansin-medieval.golden.json).

| Property | Verified value |
| --- | --- |
| Format / data version | Litematica v7, SubVersion 1, `MinecraftDataVersion = 4671` |
| Region `'Unnamed'` | `Position = (46, 38, 34)`, `Size = (-47, -39, -35)` → min `(0, 0, 0)`, `47 × 39 × 35` |
| Volume / non-air / air | `64,155` / **`10,475`** (equals `Metadata.TotalBlocks` and the sum of all 39 Y layers) / `53,680` |
| Palette / packing | `288` states (`287` non-air distinct), 9 bits/entry, **`9,022`** straddling longs |
| Distinct items / block entities | `87` items · `274` block entities · `0` fluids · `10,517` total item units |

Top materials from the verified report:

| Item | Count | Stacks + rest | Shulker boxes* | Double chests* |
| --- | ---: | ---: | ---: | ---: |
| `minecraft:spruce_planks` | 2,530 | 39 × 64 + 34 | 2 | 1 |
| `minecraft:spruce_slab` | 815 (from 774 slab blocks) | 12 × 64 + 47 | 1 | 1 |
| `minecraft:stripped_spruce_log` | 789 | 12 × 64 + 21 | 1 | 1 |
| `minecraft:azalea_leaves` | 526 | 8 × 64 + 14 | 1 | 1 |
| `minecraft:spruce_stairs` | 423 | 6 × 64 + 39 | 1 | 1 |
| `minecraft:chiseled_tuff_bricks` | 411 | 6 × 64 + 27 | 1 | 1 |
| `minecraft:moss_block` | 396 | 6 × 64 + 12 | 1 | 1 |
| `minecraft:tuff_bricks` | 362 | 5 × 64 + 42 | 1 | 1 |
| `minecraft:stripped_pale_oak_log` | 340 | 5 × 64 + 20 | 1 | 1 |
| `minecraft:pale_oak_planks` | 334 | 5 × 64 + 14 | 1 | 1 |
| `minecraft:tuff` | 323 | 5 × 64 + 3 | 1 | 1 |

Reproduce against your local copy:

```bash
python3 tools/schem.py verify-golden /path/to/mansin-medieval-ub7ndx24.litematic
SCHEM_SAMPLE=/path/to/mansin-medieval-ub7ndx24.litematic python3 tools/test_schem.py
```

### Upstream MCEdit table bug found &amp; fixed

Extracting `core.rs` into a testable crate surfaced a bug that in-mod mixin builds never exercised because `#[cfg(test)]` is not compiled: in the embedded `legacy_blocks::TABLE` raw string, every row after `0` began with **four literal spaces**, and `legacy()` called `str::parse::<u32>()` without trimming. Rust rejects leading whitespace, so all 1,694 non-air rows were silently skipped and 1.12 blocks such as granite (`1:1`) decoded as air.

Fix: dedented the table, added defensive `trim()`, exposed `TABLE` read-only, synced `tools/data/legacy_blocks.tsv` byte-for-byte with a drift test, and added a 1,695-row integrity test plus MCEdit fixtures in both engines. Existing upstream MCEdit tests (`legacy_state(1 << 4 | 1) == granite`, doors, chests, colors) now pass under `cargo test`.

## Stage 2: `schem_planner` native mod (Preview 8)

Full player guides: **[English](../mods/schem_planner/README.md)** · **[Arabic guide](../mods/schem_planner/README_AR.md)**.

### Vendoring & why `flate2` is optional

Starling's on-device native builder stages the `.smod` in an isolated directory: path dependencies escaping the package are rejected, and network crate resolution is not part of the mod build contract. [`tools/sync_schem_core.py`](../tools/sync_schem_core.py) copies `rust/schem-core/src/*.rs`, `LICENSE` and `NOTICE` into `mods/schem_planner/src/schem_core/` and generates a standalone `Cargo.toml` with concrete `version` / `edition` (no `[workspace]` inheritance) and `default = []`. Both CI workflows fail on drift via `python3 tools/sync_schem_core.py --check`, and Schematics CI copies that vendored directory to `$RUNNER_TEMP` and runs `cargo test` / `clippy` **`--offline`** against its own manifest.

### Android schematic import

`/schem folder` creates and prints the exact per-profile `host.config_dir()/schematics` path with a `CopyToClipboard` button:

- **SAF / documents provider (default):** Android **Files → Starling Preview → `config/schematics/`** supports creating folders and copying `*/*` files into them without broad storage permissions.
- **All-files access (Android 11+):** shared root `/storage/emulated/0/StarlingPreview/` (Preview, `.preview` app), `StarlingDev/` (`.dev`) or `Starling/` (release) → `config/schematics/`.
- **Isolated profile:** `<home>/profiles/<profile>/config/schematics/`.

Files are capped at 16 MiB compressed / 64 MiB inflated; directory listing is non-recursive, regular files only, ≤ 2,000 entries.

### Live game integration & verifier budget

- **Live item mapping:** `ServerHost::block_item` (`Block.asItem`), `max_stack_size` (`Item.getMaxStackSize`) and `hover_name` (`ItemStack::getHoverName` → `text_string`), plus `schem-core` crop→seed / wall→standing / fluid→bucket rules; unresolvable states are surfaced explicitly.
- **Inventory reads vs. writes:** material math reads `PlayerRef::with_inventory` across slots `0..36` + offhand `40`, capped at the scope's required count. Only `auto_place::commit_one` writes slots, inside a journalled `host.transaction` after re-checking every chosen stack is still pristine and sufficient.
- **Layer verification:** entering a layer scans non-air schematic cells at that `Y` up to **8,192** `LevelRef::block_state` reads (larger layers fall back to incremental live-delta mode); subsequent `block_changed` events update counts in O(1) from `event.old` / `event.new` after a dimension + AABB check, with no world reads.
- **HUD:** personal `Sidebar` (≤ 15 lines) and/or action bar; compact mode (default On) shows `Y=…` (`placed/total %`), one `Need` row (units left + `· N sh` shulkers, naming the scope only when it differs from the tracked layer; `/schem hud items [layer|all]` in `All` mode), an optional plain-word `Auto` row (`Manual`, `No neighbor`, …), and `hud_lines` (default **4**, `1–9`) top items as `have/total` via `hud_item_value` (never `have/remaining` or stack strings); sends are throttled (≥ 10 ticks, only on change or keepalive) and inventory re-reads are throttled (20 ticks).
- **Persistence & exports:** atomic debounced `schem_planner.state.v1` TSV at `config/schematics/schem_planner.state.tsv`, join restore in the saved dimension, and `/schem export [json|md|tsv]` writing canonical `schem.plan.v1` under `config/schematics/exports/`.

## Stage 4: `schem_planner` v0.3.0 hologram & verifier

`mods/schem_planner/src/holo_core.rs` keeps geometry, verifier facts, budgets and the wire schema game-independent; `src/holo.rs` binds them to Starling `7a34d592` client/server hosts.

- **Render path (`7a34d592`):** `set_block_extra_models` draws nothing on air, so schematic ghosts are grouped per palette `ModelRef` and submitted with `WorldDrawContext::draw_model_instances`. Copies with `color` alpha `< 0xFF` use `translucent_moving_block` (blended, back-face culled, depth tested + written, fragments below `0.10` discarded), hence `model_alpha_pct` clamps to `12..=95%`. `overlay` is ignored on alpha-blended block-state copies; verifier state therefore uses unlit two-sided `WorldQuad` shells nudged by `OVERLAY_EPS = 0.003` (no depth write, `WorldDepth::Tested`). BER sub-parts ignore per-copy tint / `hidden_faces`, and interior culling (`cull_pair`) is enabled only when both neighbours are `is_solid_render == Some(true)` and not block entities — never for slabs, stairs, glass or leaves.
- **Verifier parity:** `with_alpha(rgb, 30)` yields `0x4C` for `Missing` / `WrongBlock` / `WrongState` / `Extra`, and `placed_argb(rgb, 30)` yields `Status::Correct.overlay_argb()` = `0x2011FF11` exactly (asserted against `schem-core` in unit tests). Same-block non-exact cells refine through `verify::classify_power(.., strict = false, power = false)`, ignoring `waterlogged`, neighbour connections, stair `shape` and redstone on/off while catching real build properties (`facing`, `half`, slab `type`, `axis`). `Extra` probes run only where `Placement::wanted_ref` resolves to explicit air (`structure_void` is `None`).
- **Indexing & budgets:** `SectionPlan` walks regions in `wanted_ref` order (non-air overwrites earlier cells, air skips, trailing void removed), deduplicates into position-sorted `16³` buckets up to `MAX_INDEXED_CELLS = 150_000`, and records region boxes separately so air-region `Extra` checks never depend on the non-air index. `TickBudget` allows ≤ 4 sections / 4,096 world reads / 512 detailed classifications per client tick (the first dirty section in a tick gets up to 8,192 reads / 4,096 details so a dense `16³` section always terminates). `DrawBudget` submits nearest sections first under per-frame model and quad caps; `submit_custom_geometry` performs **no** world reads, file I/O or registry/model lookups.
- **Sync & threading:** `HoloSync` uses only `Wire`-safe primitives and owned `String` / capped `Vec`s (≤ 48 positions, ≤ 12 chunks), registered via `payload_handlers().registrar(HOLO_WIRE_VERSION).optional().play_to_client_typed` (v1 in v0.3.0, v2 in v0.3.1, **v3** in v0.3.3). The receive callback only validates and mutates `Mutex<ClientHolo>` (no `ClientHost` calls); file loading (once per `load_id`, FNV-1a checked against `source_hash`), `TargetState` / `ModelRef` resolution and section builds run in `client_tick_pre`. Server `Session::holo_sync(&self, prefs)` is non-draining; `HoloHub::sync_player` snapshots under `Store::lock`, drops the guard before `ToClient::send(&mut dyn ServerHost, ..)`, and calls `commit_holo_sent` only on success when `session.holo_refresh == sent.refresh`. Singleplayer edits flow through O(1) i64-AABB-expanded server `block_changed` / `chunk_load` hooks; remote clients also observe `client_block_changed` / `client_chunk_load`. On dimension travel Starling emits `level_load(new)` before `level_unload(old)`, so `ClientHolo::level_unload` drops `sync` only when unloading `active_level`.

## Stage 5: `schem_planner` v0.3.1 readability, ground alignment, Controls & fair auto-place

- **Tint & shell culling (`holo_core.rs` / `holo.rs`):** `TintMode::{Models, Balanced, Full}` (`Balanced` default) decouples true-colour ghost models from error shells: `Balanced` and `Full` draw `WrongBlock` / `WrongState` / `Extra` (and `Correct` only with `PlacedStyle::Faint`), while only `Full` adds `Missing` shells at `missing_argb` (`base * 44 / 76`, matching Litematica's `0x2C` vs `0x4C` ratio). Two-pass section extraction records drawn `CellVis` in `vis_by_pos` and `tint_shell_faces` skips interior faces shared by equal-status neighbours; `SectionKey.tint` re-keys cached batches. `HoloSync` v2 adds `tint_mode`, `frame_mode` and `focus_y`.
- **Single-floor ring (`FrameMode`):** `layer_edges` emits one block-floor `rect_ring` for `Single` / `Above` / `Below` (clamped to `[lo.y, hi.y]`), both boundary rings for `Range`, and `HoloSync::guide_layer` maps `All` to `Single(focus_y)`; `FrameMode::Layer` (default) pairs that ring with `origin_axes` (7 / 11 lines) and `FrameMode::Box` adds `box_edges` (≤ 23 lines).
- **Feet & ground (`auto_core.rs` / `commands.rs`):** `parse_rel_y` / `resolve_layer_arg` anchor `here`, `~` and `~±N` at `player_block_pos(..)[1]` (never a stale `last_tracked_y` / `progress.y`); `ground_surface_y` runs bounded `pick_ground_y` (`+2` up, `-16` down; open air/replaceable cell over non-air non-replaceable support) and `apply_ground_origin` uses `ground_origin_y(surface_y, dy, origin_y, lowest_non_empty_y)` in `i64` before `set_origin_and_layers` shifts the layer anchor and `Session::rebuild` stops auto-place.
- **Transactional auto-placer (`auto_core.rs` / `auto_place.rs`):** `server_tick` collects due players under `Store`, drops the lock, and calls `auto_place::run` (never starved behind the HUD/holo idle fast path; `Shared::wake_auto` sets `auto_active` + `hud_dirty`). `run` snapshots `PlanSnapshot` (`revision`, ≤ 128 `Candidate`s from `targets` + `place_costs` across ≤ 4 `active_layers`, one-shot `placed_last_pass` cursor reset vs `rotating_window`), drops `Store`, and runs ≤ 24 world/inventory probes in `execute`. Eligible `Missing` candidates pass border, `within_reach` (target AABB + support AABB ≤ `reach`, target centre ≤ `reach + 0.75`), companion clearance/conflict checks, `update_from_neighbour_shapes`, `has_block_entity == false`, `can_survive`, `is_unobstructed`, support-face reach, `plan_consumption` over pristine stacks (`damage_component().is_none()` + `pristine`: `!is_damaged()` + empty component NBT), `may_use_item_at` (target + support) and `player_place_canceled`. `commit_one` then opens **one `host.transaction` per block**, re-verifies mode / alive / `may_build` / target / companion / each slot / protection under `&dyn Host` before any `&mut` write, and stages `place_block`, `set_inventory_slot(.., shrink(take))`, deferred `play_sound` and `player_award_stat(StatType::Used)`; `living_swing` runs only after `Ok`. Post-commit `AutoState` / HUD / holo invalidation runs only if `placement.revision` still matches. Since v0.3.6 `record_pause` notifies each new `(pause, item)` key **at most once per stall episode** (an unchanged pause never re-chats; `PAUSE_FLAP_MIN_INTERVAL = 20t` separates distinct reasons without progress, flap-back to `last_notice` stays HUD-only, and `record_placed` / `record_replaced` / `stop` clear `last_notice` so the next stall after real progress or restart announces once); `auto_place::notify` uses green / gray / yellow with `pause_buttons` (`[Materials]`, `[Next layer]` + `[Layers]`, `[Layers]`, `[Easy: ON]`, `[Replace: ON]` + `[Fix with auto]`).
- **Controls (`controls.rs` / `run_control`):** **14** `KeyRegistration`s in v0.3.3 (13 in v0.3.1–v0.3.2; `InGame` context, category `schem_planner.keys.category`, row `14` = `toggle_easy` appended so rows `1..=13` stay stable) resolve in `client_setup` / lazy re-resolve on `Stale`; `client_tick_pre` consumes clicks with ≥ 2t send spacing and 100t send-error / 40t unload backoff, sending only `ControlAction` over `payload_handlers().registrar(CONTROL_WIRE_VERSION).optional().play_to_server_typed` (`schem_planner:control`, **v2** in v0.3.3). Server `run_control` enforces `control_allowed` (`CONTROL_MIN_INTERVAL = 2t`, `Option<u64>` so tick 0 passes), performs session edits + `update_hud` + `mark_saved` in one scoped `Store` block, then drops the guard before `wake_auto` / `mark_hud_dirty`, `holo.sync_player`, chat `send`, or `auto_place::run(.., once = true)`. `/schemkeys list | bind | reset` wraps `mod_key_mapping_binding` / `set_binding` / `reset_binding` (persisted in `sunrise-mods.txt`).

## Roadmap for game integration

## Stage 6: `schem_planner` v0.3.3 one-click Easy Place (+ v0.3.4–v0.3.6 naming & phone UX)

- **v0.3.4–v0.3.5 display rename & `/litematica` alias:** manifest/UI/docs title **Litematica** with an explicit unofficial-port / non-affiliation note (`masa`) and `LM` monogram; `commands::alias_usage` derives `/litematica …` from every root-delimited `/schem …` usage in `register` (`bind` takes `&str` into owned `Command::new`) while chat buttons stay `/schem …`. Package id `schem_planner`, `holo` v3 / `control` v2 / `easy` v1 channels, saved state and the width-capped `Schem: %s` sidebar title are unchanged so v0.3.5 updates in place over v0.3.1–v0.3.4. Gates: `litematica_alias_mirrors_only_schem_usages` (77 mod unit tests at v0.3.5), `msg.help_brand` (369 EN/AR keys at v0.3.5), and `test_litematica_branding_keeps_schem_planner_identity_and_aliases` (**39** tooling tests).
- **v0.3.6 phone UX & default-ON Easy:** `Prefs` defaults `easy_place_default = true` and `hud_lines = 4`; `EasyState.hold_override` + `Session::effective_easy_hold` feed `HoloSync.easy_hold` from `/schem easy hold [on|off|toggle|default]` / `[Hold: …]`, and policy-off resets both overrides to `None`. `update_hud` merges the old `Items: <scope>` + `Shulk left` rows into one `Need` (`· N sh`) row and formats rows/action bar as `have/total` (`hud_item_value`), while `auto_pause_short` / `auto_pause_label` use plain human labels (`Manual`, `No neighbor`, `Move closer`). `unified_panel_lines` groups ≤ 4-button build/info rows, `loaded_quick_lines` replaces the post-load panel dump with one hint + `[On ground] [Build at feet] [Easy: …] [Materials] [Panel]`, and `help_lines` covers Easy Place in step 3. Tests: `v036_defaults_start_easy_and_hold_on_with_four_plain_hud_rows`, `hud_item_value_shows_have_over_total_never_have_over_remaining`, `auto_state_defaults_off_and_announces_each_stall_once_without_chat_spam` (**79** mod unit tests at v0.3.6), **380** paired EN/AR keys at v0.3.6, **39** tooling tests.

- **Wire & sync:** `schem_planner:easy` v1 (`EasyPlaceHub`, `.optional()` `ToServer<EasyPlaceRequest>` carrying only `pos: [i32; 3]`, `face: [i32; 3]`, `load_id: u32`); `schem_planner:holo` **v3** adds `easy_on` / `easy_hold` / `easy_reach` (mixed into `holo_sig`, excluded from `same_geometry` so toggles update `ClientHolo::sync` in place with zero blink); `schem_planner:control` **v2** appends `ControlAction::ToggleEasyPlace` as row 14.
- **Client (`interaction_key_mapping_triggered`):** Use + main hand only (mouse, keyboard, controller and Android touch Place all enter `remote_use` → `remote_use_inner`), gated on `host.has_channel(&payload_id())`, `!host.is_paused()`, non-entity crosshair, finite eye + `rotation` `[yaw, pitch]` → `look_direction`, and active `HoloSync` in the same dimension with `easy_on` and `mode() != Off` + `loaded_geom.same_geometry`. Under `HoloHub::with_client`, `pick_request` runs `trace_ray` (≤ 24 voxel steps, ≤ `min(6.0, min(reach, block_interaction_range) + 0.5)`, stopped at crosshair hit distance + `1e-3`) probing `layer.contains(y)` + `SectionPlan::slot_at` + `classify_with(..) == Missing` (loaded air/replaceable only), with clicked `block + face` / replaceable-block fallbacks. The mutex is released before `token.send`; `Ok` → `swing_hand = false` + `Flow::Cancel`, `Held` with `!easy_hold` or < 2t spacing → silent cancel on a valid target, `Err` → 20t backoff + `Flow::Continue`.
- **Server (`handle_request`):** scoped `Store` gate checks `prefs.enabled` + `effective_easy_place`, ≥ 2t `request_allowed`, exact non-zero `load_id` match (stale clicks dropped quietly), dimension, `layer_mode.contains(y)` and O(1) `candidate_for` (early gate refusals throttle via `EasyState::notice_due`, 40t). After the guard drops: live eye/level/dimension, `effective_break_reach(reach_blocks(auto_reach_tenths), block_interaction_range)`, `aim_consistent(eye, view_vector, pos, reach)`, and live `classify_with` (`Placed` no-op, `Unknown` → `Unloaded`, `Wrong` → `WrongPresent` with no dig, `Missing` → shared `auto_place::place_missing_candidate` with `support_face_for` preferred support → `commit_one`). Committed base + companion cells update `easy.placed_total`, `inv_dirty`, `mark_holo_pos`, `invalidate_hud` + `mark_hud_dirty`; refusals re-check `placement.revision` under `Store` before `player.action_bar`.
- **Gates:** `test_tooling.py` adds `test_easy_place_channel_is_optional_cancellable_and_lock_free` (37 tooling tests) and v0.3.3 / 368-key EN+AR guide needles; unit tests cover DDA / look / aim / wire / `i32::MIN` coordinates / face mapping / pacing & notice throttle (`easy_core`, 7), pure `pick_request` closest-first / layer / support-face & replaceable fallbacks (`easy_place`, 3), `SectionPlan::slot_at` interned-palette & cap precedence, and `toggle_easy` aliases (`76` mod unit tests total).

## Stage 7: `schem_planner` v0.5.0 client-only ghost build

- **Why:** the hologram is normally built by the **server** half, which is what lets Easy Place answer a click. That means the mod has to be installed on the server. `/schemlocal` closes the gap for a lone player: the client reads its **own** schematic file and draws the same `HoloSync` locally.
- **Path:** `ClientHolo.local_want: Option<LocalWant>` holds `{file_name, origin, rotation, mirror, layer_kind, layer_a, layer_b, revision, stamp, source_hash}`. `LocalWant::snapshot(dimension, prefs)` fills `HoloSync` with `easy_on = false`, `easy_hold = false` and `full = true`; `ClientHolo::tick` assigns it **only** when `!host.has_channel(&payload_id())`, so a server that runs the mod keeps the authoritative snapshot and the two can never fight.
- **Cost:** each tick does one `stat` (`local_stamp`: size + mtime). The file is read and hashed only when that stamp changes, which bumps `revision` and drops `loaded_geom`, i.e. the existing cache invalidation, not a new one.
- **Commands:** `/schemlocal load <file:string>`, `layer <y:integer>`, `layer here`, `pos <x> <y> <z>`, `rotate`, `mirror`, `off` — read through `CommandInvocation::argument(name)` (`local_arg` / `local_int` / `local_pos`), matching the `usage`'s declared `<name:kind>`.
- **Load origin:** player feet, with Y lowered by the lowest non-air layer of the placement, so builds do not float; the default layer mode is `All` (whole ghost, like a holoprint) and `/schemlocal layer` switches to `Single(y)`.
- **Boundary:** nothing on this path writes: no `host.transaction`, no `send_payload_to_server`. Because there is no channel, `easy_place` already returns `Flow::Continue` before it touches a click, and the snapshot forces `easy_on = false` regardless of `Prefs`.
- **Gates:** `local_want_never_enables_easy_place_and_keeps_what_it_was_told` and `local_want_snapshot_is_stable_so_the_ghost_is_not_rebuilt_every_tick` (**82** mod unit tests), **391** paired EN/AR keys, **39** tooling tests, Clippy `-D warnings` green against the pinned SDK.

| Stage | Deliverable | State |
| --- | --- | --- |
| **1 — Core &amp; reports** | Standalone `schem-core`, `schem-cli`, stdlib `schem.py`, canonical `schem.report.v1`, 8 cross-checked fixtures, real-sample golden, CI | ✅ Complete |
| **2 — Preview 8 native `.smod`** | Safe `mod_api` build planner in EN/AR: all 4 formats via std-only `inflate`, live items &amp; stack sizes, `Total / Carried / To gather` + shulkers, origin / rotation / mirror / `LayerMode`, touch buttons, personal HUD, atomic state restore, `schem.plan.v1` export | 🧪 Packaged &amp; CI-gated (`experimental`; awaiting on-device ARM64 verification) |
| **3 — Verifier &amp; progress polish** | On-device ARM64 tuning of bounded layer scans / live deltas (`Correct`, `Missing`, `Extra`, `WrongBlock`, `WrongState` via `verify::classify`), multi-region tallies, large-build stress tests | 📋 Planned |
| **4 — Hologram &amp; verifier (`v0.3.0`)** | Translucent `ModelInstance` copies, five-color verifier shells, section cache &amp; budgets, typed `schem_planner:holo` sync, `/schemholo` | ✅ Shipped &amp; host-SDK CI-gated (`experimental`; Android hologram + HUD captured in [On-device captures](#on-device-captures-android)) |
| **7 — Client-only ghost (`v0.5.0`)** | `/schemlocal` on servers without the mod: client-read `LocalWant` → `HoloSync`, `stat`-based file invalidation, Easy Place forced off, no packets and no world writes | 🧪 Packaged & host-SDK CI-gated (on-device verification pending) |
| **6 — One-click Easy Place (`v0.3.3`; `v0.3.5` Litematica name + `/litematica`; `v0.3.6` default ON + `easy hold`, short HUD & quiet pauses)** | `easy_core.rs` (DDA `trace_ray`, `look_direction`, `aim_consistent`, `EasyPlaceRequest`, `EasyState`), `easy_place.rs` (`interaction_key_mapping_triggered` → optional `schem_planner:easy` v1 → lock-free server gate → shared `place_missing_candidate`), `SectionPlan::slot_at`, `HoloSync` v3 Easy fields (no geometry rebuild), `/schem easy` + `[Easy: …]` + `toggle_easy` (`schem_planner:control` v2) | 🧪 Packaged &amp; host-SDK CI-gated (`experimental`; on-device verification pending) |
| **5 — Readability, ground, Controls &amp; fair place (`v0.3.1`)** | Models / Balanced / Full tint + equal-status face culling, single-floor layer ring, feet / `~±N` / `[On ground]` alignment, one-screen `/schem` panel + compact ≤ 15-line HUD, 13 rebindable Controls + `/schemkeys` + closed `schem_planner:control`, opt-in default-OFF transactional Survival-fair auto-placer | 🧪 Packaged &amp; host-SDK CI-gated (`experimental`; on-device verification pending) |

Client-side printer cheats, reach extension beyond vanilla caps, block breaking / wrong-block overwriting, item fabrication, NBT stripping and world-edit commands remain **out of scope**. Automated placement is confined to the opt-in, default-OFF, server-journalled single-block transactions above so Survival cost, reach, protection and other mods' vetoes are always preserved.

## On-device captures (Android)

Two landscape captures (`1600×720`, EXIF/XMP-stripped, ≤ 400 KiB each, enforced by `RepoDocsTests.test_brand_assets_dimensions`) of [`mansin-medieval-ub7ndx24.litematic`](#real-sample-mansin-medieval-ub7ndx24litematic) on **Starling Preview 8** (MC `26.3`, Android ARM64):

| Capture | What it shows |
| --- | --- |
| <img src="assets/schem_planner/android-all-layers-hud.jpg" alt="True-colour mansion hologram with all-layer Android HUD" width="100%"> | **All layers (`190557`, captured on v0.3.5):** translucent true-colour ghosts and compact touch HUD — `Layer Y=-51` (`0/223`), `Items: All` (`0/10517`), `Shulk left` `80`, stack + remainder rows (v0.3.6 shortens this to `Y=…`, one `Need · N sh` row and `have/total`). |
| <img src="assets/schem_planner/android-single-layer-box.jpg" alt="Single-layer foundation hologram with full placement box and layer-scoped Android HUD" width="100%"> | **Single layer + `Box` frame (`190326`, captured on v0.3.5):** foundation footprint with yellow placement box — `Layer Y=-60` (`0/920`), `Items: Y=-60` (`0/920`), `Shulk left` `11`. |

- **Screen recording:** [▶ `XRecorder_20261208_02.mp4` on Google Drive](https://drive.google.com/file/d/1uo7RdScjHcAzNt9530n94Fcy6idlkiP7/view) (view-only link, `111,942,011` bytes / ~`106.8 MiB`) — linked rather than committed because it exceeds both the Drive connector's `100 MiB` download cap and GitHub's `100 MB` non-LFS file limit. For inline GitHub playback, attach a trimmed `< 100 MB` clip to a PR / issue / release description (`user-attachments`), or attach the original MP4 as a release asset from the browser.
- **Scope:** the stills exercise Android touch play with hologram rendering, layer scoping, `Box` framing and the compact HUD. `schem_planner` remains **`experimental`**; these captures predate v0.3.6's shorter HUD (fresh v0.3.6 stills + Easy Place / Survival auto-place on-device verification stay open in [ROADMAP.md](ROADMAP.md)).

## Attribution &amp; licensing

- Adapted from the game-independent `core.rs` of the **MIT-licensed** Litematica Horizon port (`keksi2k`, 2026) / **[Horizonmatica](https://github.com/horizon-rust/horizonmatica)** ([Horizon](https://github.com/horizon-rust/horizon)).
- Original schematic mod design: **[Litematica](https://github.com/maruohon/litematica)** by **masa (`maruohon`)**, maintained for newer versions by **[Sakura-Ryoko](https://github.com/Sakura-Ryoko)**; printer design credit: **[aleksilassila / litematica-printer](https://github.com/aleksilassila/litematica-printer)**.
- Upstream Litematica and MaLiLib are **LGPLv3**: no code, classes, translations, or assets were copied from the Fabric JARs into this MIT repository.
- Upstream MIT terms and credits are preserved in [`rust/schem-core/LICENSE`](../rust/schem-core/LICENSE), [`rust/schem-core/NOTICE`](../rust/schem-core/NOTICE), [`mods/schem_planner/NOTICE`](../mods/schem_planner/NOTICE), and the synced `LICENSE` / `NOTICE` inside the `.smod`. Sample build credit: **`ImBlueMoonMc`**.

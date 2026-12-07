# Schematic toolkit (Litematica-inspired build planning for Starling)

This toolkit brings Litematica-inspired, **non-cheat** build planning to **Starling Preview** (Minecraft: Java Edition `26.3` on Android): load a schematic, count exactly what it needs, convert counts into **stacks → shulker boxes → double chests**, break non-air blocks down **per Y layer**, follow a touch-first in-game layer guide, and convert supported formats into a clean `.litematic` v7 file.

- **Stage 1 — Rust:** [`rust/schem-core`](../rust/schem-core/README.md) library + [`rust/schem-cli`](../rust/README.md) binary (`std` + pure-Rust `flate2` by default, or `--no-default-features` with safe-Rust `inflate` for gzip/zlib/raw NBT; `#![forbid(unsafe_code)]`; no game or rendering dependencies).
- **Stage 1 — Python:** [`tools/schem.py`](../tools/schem.py) CLI using **only the Python 3.11+ standard library** (including NBT, gzip/zlib, bit arrays, all four readers, and the v7 writer).
- **Stage 2 — In-game mod:** [`mods/schem_planner`](../mods/schem_planner/README.md) ([Arabic guide](../mods/schem_planner/README_AR.md)), a native `.smod` (`experimental`) that syncs `schem-core` in-tree, maps states through the live `26.3` item registry & stack sizes, shows a personal EN/AR sidebar/action-bar guide, persists placements per player, and exports **`schem.plan.v1`** plans.
- **Shared contract:** `schem-cli` (`flate2` and `--pure-inflate`) and `tools/schem.py` emit canonical **`schem.report.v1`** JSON checked **byte-for-byte** against each other in [Schematics CI](https://github.com/markosbin4u/Mod-starling-/actions/workflows/schematics.yml).
- **Non-cheat boundary:** the auto-build **`printer` planner is deliberately excluded**. Reports, layer guides, placements, and verification assist builders without auto-placing blocks.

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
| Mod-side gates | **40 Rust unit tests** in `mods/schem_planner/src` (`lib` 2, `text` 2, `commands` 6, `session` 7, `holo_core` 15, `holo` 8: arg/override parsing, layer resolution, file guards, live mapping, HUD modes, `NoGame` prefs &amp; hologram budgets, alpha/ARGB parity, `SectionPlan` region dedup &amp; cap, `TickBudget`/`DrawBudget`, cull/shell faces, `HoloSync` validation &amp; roundtrip, `load_id` reload, dimension load-before-unload, dirty overflow, `classify_power` refinement, `Extra` air-vs-void, guide/section bounds) + **`SchemPlannerGateTests`** in `tools/test_tooling.py` (vendored sync &amp; zero external deps, `/schem` trie + buttons, public-build entry lint, EN/AR `trN` `%s` arity &amp; orphan keys across **215** keys, setting condition order, and hologram hot-path / `Wire` / lock-order checks); `sync_schem_core.py --check` runs in **both** workflows | Mods CI (`native-sdk-check` host check + test + Clippy) + Schematics CI |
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
- **Read-only inventory:** `PlayerRef::with_inventory` sums slots `0..36` + offhand `40`, capped at the scope's required count.
- **Layer verification:** entering a layer scans non-air schematic cells at that `Y` up to **8,192** `LevelRef::block_state` reads (larger layers fall back to incremental live-delta mode); subsequent `block_changed` events update counts in O(1) from `event.old` / `event.new` after a dimension + AABB check, with no world reads.
- **HUD:** personal `Sidebar` (≤ 15 lines) and/or action bar; sends are throttled (≥ 10 ticks, only on change or keepalive) and inventory re-reads are throttled (20 ticks).
- **Persistence & exports:** atomic debounced `schem_planner.state.v1` TSV at `config/schematics/schem_planner.state.tsv`, join restore in the saved dimension, and `/schem export [json|md|tsv]` writing canonical `schem.plan.v1` under `config/schematics/exports/`.

## Stage 4: `schem_planner` v0.3.0 hologram & verifier

`mods/schem_planner/src/holo_core.rs` keeps geometry, verifier facts, budgets and the wire schema game-independent; `src/holo.rs` binds them to Starling `7a34d592` client/server hosts.

- **Render path (`7a34d592`):** `set_block_extra_models` draws nothing on air, so schematic ghosts are grouped per palette `ModelRef` and submitted with `WorldDrawContext::draw_model_instances`. Copies with `color` alpha `< 0xFF` use `translucent_moving_block` (blended, back-face culled, depth tested + written, fragments below `0.10` discarded), hence `model_alpha_pct` clamps to `12..=95%`. `overlay` is ignored on alpha-blended block-state copies; verifier state therefore uses unlit two-sided `WorldQuad` shells nudged by `OVERLAY_EPS = 0.003` (no depth write, `WorldDepth::Tested`). BER sub-parts ignore per-copy tint / `hidden_faces`, and interior culling (`cull_pair`) is enabled only when both neighbours are `is_solid_render == Some(true)` and not block entities — never for slabs, stairs, glass or leaves.
- **Verifier parity:** `with_alpha(rgb, 30)` yields `0x4C` for `Missing` / `WrongBlock` / `WrongState` / `Extra`, and `placed_argb(rgb, 30)` yields `Status::Correct.overlay_argb()` = `0x2011FF11` exactly (asserted against `schem-core` in unit tests). Same-block non-exact cells refine through `verify::classify_power(.., strict = false, power = false)`, ignoring `waterlogged`, neighbour connections, stair `shape` and redstone on/off while catching real build properties (`facing`, `half`, slab `type`, `axis`). `Extra` probes run only where `Placement::wanted_ref` resolves to explicit air (`structure_void` is `None`).
- **Indexing & budgets:** `SectionPlan` walks regions in `wanted_ref` order (non-air overwrites earlier cells, air skips, trailing void removed), deduplicates into position-sorted `16³` buckets up to `MAX_INDEXED_CELLS = 150_000`, and records region boxes separately so air-region `Extra` checks never depend on the non-air index. `TickBudget` allows ≤ 4 sections / 4,096 world reads / 512 detailed classifications per client tick (the first dirty section in a tick gets up to 8,192 reads / 4,096 details so a dense `16³` section always terminates). `DrawBudget` submits nearest sections first under per-frame model and quad caps; `submit_custom_geometry` performs **no** world reads, file I/O or registry/model lookups.
- **Sync & threading:** `HoloSync` uses only `Wire`-safe primitives and owned `String` / capped `Vec`s (≤ 48 positions, ≤ 12 chunks), registered via `payload_handlers().registrar("1").optional().play_to_client_typed`. The receive callback only validates and mutates `Mutex<ClientHolo>` (no `ClientHost` calls); file loading (once per `load_id`, FNV-1a checked against `source_hash`), `TargetState` / `ModelRef` resolution and section builds run in `client_tick_pre`. Server `Session::holo_sync(&self, prefs)` is non-draining; `HoloHub::sync_player` snapshots under `Store::lock`, drops the guard before `ToClient::send(&mut dyn ServerHost, ..)`, and calls `commit_holo_sent` only on success when `session.holo_refresh == sent.refresh`. Singleplayer edits flow through O(1) i64-AABB-expanded server `block_changed` / `chunk_load` hooks; remote clients also observe `client_block_changed` / `client_chunk_load`. On dimension travel Starling emits `level_load(new)` before `level_unload(old)`, so `ClientHolo::level_unload` drops `sync` only when unloading `active_level`.

## Roadmap for game integration

| Stage | Deliverable | State |
| --- | --- | --- |
| **1 — Core &amp; reports** | Standalone `schem-core`, `schem-cli`, stdlib `schem.py`, canonical `schem.report.v1`, 8 cross-checked fixtures, real-sample golden, CI | ✅ Complete |
| **2 — Preview 8 native `.smod`** | Safe `mod_api` build planner in EN/AR: all 4 formats via std-only `inflate`, live items &amp; stack sizes, `Total / Carried / To gather` + shulkers, origin / rotation / mirror / `LayerMode`, touch buttons, personal HUD, atomic state restore, `schem.plan.v1` export | 🧪 Packaged &amp; CI-gated (`experimental`; awaiting on-device ARM64 verification) |
| **3 — Verifier &amp; progress polish** | On-device ARM64 tuning of bounded layer scans / live deltas (`Correct`, `Missing`, `Extra`, `WrongBlock`, `WrongState` via `verify::classify`), multi-region tallies, large-build stress tests | 📋 Planned |
| **4 — Hologram feasibility spike** | Investigate translucent schematic overlay support on Sunrise; isolate or adapt rendering only if a supported public path exists | 🧪 Research |

Auto-printer / auto-placement remains **out of scope** for public/community builds (`#mods` rule: cheat/hack mods are not acceptable). At most, single-player-only placement planning data stays in `schem-core` consumers without automated world interaction.

## Attribution &amp; licensing

- Adapted from the game-independent `core.rs` of the **MIT-licensed** Litematica Horizon port (`keksi2k`, 2026) / **[Horizonmatica](https://github.com/horizon-rust/horizonmatica)** ([Horizon](https://github.com/horizon-rust/horizon)).
- Original schematic mod design: **[Litematica](https://github.com/maruohon/litematica)** by **masa (`maruohon`)**, maintained for newer versions by **[Sakura-Ryoko](https://github.com/Sakura-Ryoko)**; printer design credit: **[aleksilassila / litematica-printer](https://github.com/aleksilassila/litematica-printer)**.
- Upstream Litematica and MaLiLib are **LGPLv3**: no code, classes, translations, or assets were copied from the Fabric JARs into this MIT repository.
- Upstream MIT terms and credits are preserved in [`rust/schem-core/LICENSE`](../rust/schem-core/LICENSE), [`rust/schem-core/NOTICE`](../rust/schem-core/NOTICE), [`mods/schem_planner/NOTICE`](../mods/schem_planner/NOTICE), and the synced `LICENSE` / `NOTICE` inside the `.smod`. Sample build credit: **`ImBlueMoonMc`**.

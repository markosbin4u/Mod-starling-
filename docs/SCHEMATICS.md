# Schematic toolkit (Litematica-inspired build planning for Starling)

Stage 1 delivers the **game-independent core** of a Litematica-inspired build-planning toolkit for **Starling Preview** (Minecraft: Java Edition `26.3` on Android): load a schematic, count exactly what it needs, convert counts into **stacks → shulker boxes → double chests**, break non-air blocks down **per Y layer**, and convert supported formats into a clean `.litematic` v7 file.

- **Rust:** [`rust/schem-core`](../rust/schem-core/README.md) library + [`rust/schem-cli`](../rust/README.md) binary (`std` + pure-Rust `flate2` for gzip/zlib; `#![forbid(unsafe_code)]`; no game or rendering dependencies).
- **Python:** [`tools/schem.py`](../tools/schem.py) CLI using **only the Python 3.11+ standard library** (including NBT, gzip/zlib, bit arrays, all four readers, and the v7 writer).
- **Shared contract:** both engines emit canonical **`schem.report.v1`** JSON and are checked **byte-for-byte** against each other in [Schematics CI](https://github.com/markosbin4u/Mod-starling-/actions/workflows/schematics.yml).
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
cargo test --workspace --all-targets
cargo run -p schem-cli -- report ../path/to/build.litematic --json
cargo run -p schem-cli -- inspect ../path/to/build.schem
cargo run -p schem-cli -- roundtrip ../path/to/build.schem /tmp/build.litematic
```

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
| Rust unit + regression | **48 tests**: upstream area/bitarray/NBT/formats/materials/placement/transform/verify tests + straddling 288-state v7 report, zlib NBT parity, canonical JSON stability, and 1,695-row legacy-table integrity | `cargo test --workspace --all-targets` in Schematics CI |
| Rust lints | `cargo clippy --workspace --all-targets -- -D warnings` | Schematics CI |
| Python stdlib suite | **27 tests**: NBT widths/MUTF-8/truncation, independent big-int bitarray model, material &amp; container edge cases, all 6 fixtures, cell-exact roundtrips, legacy TSV↔Rust `TABLE` sync, `ci_annotate`, workflow YAML indent guard, CLI | Local + `python-tool` + cross-check job |
| Cross-language parity | `schem-cli` vs `schem.py` canonical JSON compared **byte-for-byte** across **6 fixtures × 3 option sets** (`default`, `--no-fluids`, `--no-layers`), plus example Markdown/TSV/JSON &amp; v7 conversions uploaded as CI artifacts | Schematics CI (`SCHEM_REQUIRE_RUST=1`) |
| Real-world sample | `mansin-medieval-ub7ndx24.litematic` checked against recorded digest + aggregate golden + `Metadata.TotalBlocks` + full 64,155-cell roundtrip; byte-identical Rust check also runs automatically when `SCHEM_SAMPLE` / `fixtures/local/` is mounted | Verified locally; opt-in path in CI |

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

## Roadmap for game integration

| Stage | Deliverable | State |
| --- | --- | --- |
| **1 — Core &amp; reports** | Standalone `schem-core`, `schem-cli`, stdlib `schem.py`, canonical `schem.report.v1`, cross-checked fixtures, real-sample golden, CI | ✅ Complete |
| **2 — Preview 8 native `.smod`** | Safe `mod_api` build-planner UI in English &amp; Arabic (`en_us` / `ar_sa`): import `.litematic`/`.schem`, material &amp; layer views, origin / rotation / mirror / layer mode, live item stack sizes, touch-first menus, documented Android import | 📋 Next |
| **3 — World verifier &amp; progress** | Bounded scheduled scanning (no per-tick full scans) using `verify::classify` / `Tally` (`Correct`, `Missing`, `Extra`, `WrongBlock`, `WrongState`), layer-by-layer progress, phone-tested on ARM64 | 📋 Planned |
| **4 — Hologram feasibility spike** | Investigate translucent schematic overlay support on Sunrise; isolate or adapt rendering only if a supported path exists | 🧪 Research |

Auto-printer / auto-placement remains **out of scope** for public/community builds (`#mods` rule: cheat/hack mods are not acceptable). At most, single-player-only placement planning data stays in `schem-core` consumers without automated world interaction.

## Attribution &amp; licensing

- Adapted from the game-independent `core.rs` of the **MIT-licensed** Litematica Horizon port (`keksi2k`, 2026) / **[Horizonmatica](https://github.com/horizon-rust/horizonmatica)** ([Horizon](https://github.com/horizon-rust/horizon)).
- Original schematic mod design: **[Litematica](https://github.com/maruohon/litematica)** by **masa (`maruohon`)**, maintained for newer versions by **[Sakura-Ryoko](https://github.com/Sakura-Ryoko)**; printer design credit: **[aleksilassila / litematica-printer](https://github.com/aleksilassila/litematica-printer)**.
- Upstream Litematica and MaLiLib are **LGPLv3**: no code, classes, translations, or assets were copied from the Fabric JARs into this MIT repository.
- Upstream MIT terms and credits are preserved in [`rust/schem-core/LICENSE`](../rust/schem-core/LICENSE) and [`rust/schem-core/NOTICE`](../rust/schem-core/NOTICE). Sample build credit: **`ImBlueMoonMc`**.

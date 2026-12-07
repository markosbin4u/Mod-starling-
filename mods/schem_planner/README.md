# Schematic Build Planner

`schem_planner` · `native` · v`0.3.0` · `side = "both"` · **[Arabic guide](README_AR.md)**

Touch-first, English/Arabic, **strictly non-cheat** build planner for Starling Preview on Android, inspired by Litematica's material list, placement transforms and layer modes — without an auto-printer or any world-editing shortcut.

| Field | Value |
| --- | --- |
| **Target** | Starling Preview 8 (`preview-2026.12.05`) · Minecraft Java `26.3` · Sunrise `7a34d592` |
| **Status** | `experimental` (packaged + CI-gated; pending in-game verification on Android ARM64) |
| **Package** | [`dist/schem_planner.smod`](../../dist/schem_planner.smod) |
| **Runtime dependencies** | `sunrise-mod-api` + vendored `schem-core` (safe Rust, **zero crates.io packages**) |
| **License / credits** | [MIT](../../LICENSE) · [NOTICE](NOTICE) |

## What it does

- **Imports four schematic formats** from `config/schematics/`: Litematica `.litematic` v1–v7 (straddling palettes, negative region sizes, multi-region), Sponge `.schem` v1–v3, vanilla structure `.nbt`, and MCEdit 1.12 `.schematic`, whether gzip, zlib, or uncompressed NBT.
- **Counts what you actually bring:** live game-registry item resolution (`Block.asItem`, crop/stem seed mapping, standing/wall variants, fluid buckets), real `Item.maxStackSize` (16 for ender pearls, 1 for water buckets, modded overrides), localized `hoverName` labels, `stacks + remainder`, **27-slot shulker boxes**, and **54-slot double chests**.
- **Separates Total / Carried / To gather:** reads main inventory + hotbar + offhand (read-only), caps useful carried items at what the scope needs, and computes remaining shulkers after what you already carry.
- **Guides layer by layer:** `All`, `Single`, `Above`, `Below` and `Range` in world `Y`, non-empty layer stepping, clickable per-`Y` layer list, and overlap-exact multi-region counting (union-find over touching region boxes; later non-air regions win, matching Litematica).
- **Personal HUD:** private per-player `Sidebar` (never more than 15 lines) and/or action bar showing layer progress (`placed / total`, percent) and top materials. One bounded scan of at most **8,192 non-air cells** runs when entering a layer; afterwards `block_changed` updates counts in **O(1)** from `old` / `new` states inside the placement AABB — no per-tick world scans.
- **Touch placement controls:** tappable chat buttons for loading files, nudging origin (`1 / 4 / 8 / 16` block steps or `/schem origin set ~ ~ ~`), 90-degree rotation, X/Z mirroring, layer stepping, sort order, HUD mode, exporting and unloading.
- **Remembers your placement:** per-player origin, rotation, mirror, dimension and layer mode are saved to `config/schematics/schem_planner.state.tsv` (`schem_planner.state.v1`, debounced + atomic rename) and restored on join when the file is still present in the same dimension.
- **Exports build plans:** `/schem export [json|md|tsv]` writes canonical **`schem.plan.v1`** JSON, Markdown, or spreadsheet TSV to `config/schematics/exports/<name>.plan.<ext>` with a tap-to-copy path button.

## Non-cheat guarantee

- Every `/schem` usage registers at **permission level 0** and manages only the calling player's personal planner state.
- The mod **never** places, breaks or rotates blocks in the world, never gives items, never teleports, and never invokes `/setblock`, `/fill`, `/clone` or `/give`.
- World access is read-only (`LevelRef::block_state`, `block_changed` observation, `PlayerRef::with_inventory`). You gather and place every block yourself in Survival or Creative.
- Unknown blocks from uninstalled mods are reported explicitly under **Unresolved** rather than silently dropped.

## Install on Android

1. Download [`dist/schem_planner.smod`](../../dist/schem_planner.smod) (or build it from source below).
2. Open it from **Downloads** / your file manager with **Starling Preview**.
3. In **Options > Mods**, enable **Schematic Build Planner**, tap **Compile**, and wait for `libschem_planner.so` (Android **ARM64** + internet required). Because the crate uses only the game SDK and its vendored `schem-core`, Compile v2 stages no third-party crates.
4. **Restart Starling Preview**, then re-enter your world. Re-run **Compile** after every Starling Preview APK update.

### Copy schematics onto the phone

Run **`/schem folder`** in-game to see the exact path for your setup and tap **`[Copy path]`**.

| Starling storage mode | Where `config/schematics/` lives |
| --- | --- |
| Default (no All-files grant) | Android **Files** app → **Starling Preview** (documents provider) → `config/schematics/` |
| Shared storage granted (`Android 11+` All-files access) | Internal storage → `StarlingPreview/` (`Starling/` for release, `StarlingDev/` for dev) → `config/schematics/` |
| Isolated launcher profile | `<game root>/profiles/<profile>/config/schematics/` |

1. Create `config/schematics/` (running `/schem folder` creates it automatically).
2. Copy `.litematic`, `.schem`, `.schematic` or `.nbt` files directly into that folder (not into `exports/`; subfolders are not scanned). File names must be plain names without `/`, `\`, `:` or leading `.`, at most 255 bytes and **16 MiB** compressed (64 MiB unpacked cap).
3. In chat run **`/schem list`** and tap **`[Load]`** next to a file, or type **`/schem load "my house.litematic"`**. With no coordinates, the origin is your current block position; use `/schem load <file> <x> <y> <z>` (including `~ ~ ~`) to place it elsewhere.

## `/schem` commands

| Usage | Action |
| --- | --- |
| `/schem` · `/schem info` | Placement summary (size, DataVersion, bounds, rotation, mirror, layer mode, items, shulkers, unresolved states) + touch control buttons |
| `/schem help` | Localized quick-start guide and non-cheat note |
| `/schem folder` | Exact on-device `config/schematics` path + `[Copy path]` + Android import instructions |
| `/schem list [page]` | Paginated files with size and tappable `[Load]` buttons |
| `/schem load <file> [x y z]` | Load at your feet or at `block_pos` (supports `~` / `^`) |
| `/schem unload` | Unload placement and clear your personal sidebar |
| `/schem materials [all] [page]` | `Total / Carried / To gather` with real stacks and shulker counts for the current layer scope, or `all` layers |
| `/schem sort` | Cycle material sort: most left to gather → largest total → item ID |
| `/schem layers [page]` | Non-empty world `Y` layers with block/item totals and `[View]` buttons |
| `/schem origin` | Nudge pad (`±X`, `±Y`, `±Z`), step-size buttons and `[Origin here]` |
| `/schem origin here` · `/schem origin set <pos>` | Move origin to your block position or explicit `block_pos` (layer anchor shifts with `Y`) |
| `/schem origin move <dx> <dy> <dz>` · `/schem step <1..64>` | Relative origin nudge / set touch-pad step size |
| `/schem rotate [0\|90\|180\|270\|cw\|ccw\|next\|prev]` | Rotate property-aware block states around the origin (no argument = +90°) |
| `/schem mirror [none\|flip-z\|flip-x]` | Mirror across Z (left/right) or X (front/back) with property updates (no argument cycles) |
| `/schem layer` | Current layer mode, `[Prev]` / `[Next]` / `±5` stepping, mode buttons and layer check |
| `/schem layer <all\|single\|above\|below\|range\|here\|next\|prev>` | Change layer mode anchored at the current layer (or your `Y` from `All`) |
| `/schem layer at <Y>` · `/schem layer range <min> <max>` · `/schem layer step <delta>` | Jump to world `Y`, set an inclusive range, or step layers (skips empty layers by default) |
| `/schem hud [off\|sidebar\|actionbar\|both\|default]` | Cycle or set your personal HUD override (`default` follows Options > Mods) |
| `/schem verify` | Re-scan the current layer (bounded) and report placed / remaining counts |
| `/schem export [json\|md\|tsv]` | Write `schem.plan.v1` JSON / Markdown / TSV to `config/schematics/exports/` |

> **Brigadier note:** file names are `string` arguments, so quote names containing spaces (`/schem load "oak house.litematic"`). Colon-separated layer tokens (`"single:70"`, `"range:64:68"`) are accepted when quoted, while buttons use unquoted `/schem layer at <Y>` and `/schem layer range <min> <max>` so vanilla command parsing always succeeds.

## Live settings (Options > Mods > Schematic Build Planner)

| Setting | Default | Notes |
| --- | --- | --- |
| Enable planner | On | Disables commands/HUD and clears shown personal sidebars on the next tick |
| Restore placement on join | On | Reloads your saved placement when its file exists in the same dimension; warns once if missing/corrupt |
| HUD display | Sidebar | `Off`, `Sidebar`, `Action bar`, `Sidebar + action bar` |
| Material rows in sidebar | 6 (1–9) | Shown when HUD display is `Sidebar`; total lines always stay within vanilla's 15-line limit |
| Count fluids as buckets | On | Rebuilds cached plans live when toggled |
| Default layer mode | All layers | Applied to newly loaded schematics without a saved row |
| Range height | 5 (2–16) | Shown only when Default layer mode is `Layer range` (`show_setting_when_choice`) |
| Skip empty layers | On | Prev/Next jump between non-empty `Y` layers |
| Material sort order | Most left to gather | `/schem sort` overrides per session |

## Performance & safety budgets

| Concern | Bound |
| --- | --- |
| File I/O in ticks | **None.** Reads happen only on `list` / `load` / join restore; state writes are debounced (40 ticks after edits) or immediate on load/unload/logout/stopping, via `.tmp` + rename |
| Directory / state / export limits | Non-recursive, regular files only (no symlinks), ≤ 2,000 listed files; ≤ 16 MiB input / 64 MiB inflated; state ≤ 1 MiB / 4,096 rows |
| Plan rebuilds | Only on load, origin/rotation/mirror change, or fluid-setting change (`Placement::revision`-keyed); each distinct palette state maps once |
| Layer world reads | One pass over non-air schematic cells at the tracked `Y`, capped at **8,192** `level.block_state` reads; larger layers switch to incremental live-delta mode instead of blocking a tick |
| Block changes | AABB + dimension check first, then O(1) bucket update from `event.old` / `event.new` with **zero** world reads |
| HUD network sends | At most every 10 ticks per player, skipped when unchanged (action bar keepalive 40 ticks; sidebar keepalive 100 ticks); carried items re-read at most every 20 ticks while HUD is visible |
| Unloaded chunks / other dimension | `block_state` returning `None` counts as `Unknown`, never loads chunks; HUD shows the placement's dimension when you are elsewhere |

## Troubleshooting

- **`File '…' was not found`:** run `/schem folder`, copy the file into that exact `config/schematics/` directory (not `Downloads/`), then `/schem list`.
- **`Unresolved block states: …`:** the schematic uses blocks from a mod not installed on your Starling instance, or a block ID that changed across versions. Install the content mod or substitute those blocks manually; `/schem materials` lists the top unresolved states.
- **Older `DataVersion` / property mismatch:** exact `BlockState` handle matching is used first; if an old property string no longer parses on `26.3`, matching falls back to the resolved block so renamed properties do not stall progress.
- **Large layer shows `Large layer: live delta`:** the layer has more than 8,192 non-air cells; the mod refuses to stall the server tick and counts newly placed blocks incrementally from block changes.
- **Personal sidebar missing:** another world scoreboard packet can reclaim the ordinary sidebar slot; run `/schem hud` or `/schem` to re-send your personal sidebar.

## Architecture & development

`rust/schem-core` is the single source of truth. Starling's native builder refuses path dependencies that escape the `.smod`, so [`tools/sync_schem_core.py`](../../tools/sync_schem_core.py) copies the core sources, `LICENSE` and `NOTICE` into `src/schem_core/` and generates a concrete, `[workspace]`-free, **dependency-free** `src/schem_core/Cargo.toml` (`default = []`, `flate2-backend = []`).

- Desktop `schem-core` defaults to `flate2-backend` (`flate2` with `rust_backend`); the `.smod` build disables default features and decodes RFC 1950 / 1951 / 1952 through `schem_core::inflate` (safe Rust, `#![forbid(unsafe_code)]`).
- `schem_core::plan` owns game-independent placement plans, stack/shulker math, gather summaries, `schem.plan.v1` exporters and bounded TSV state encoding.
- `src/session.rs` bridges live `mod_api` registries, inventory reads, layer progress and personal HUD; `src/commands.rs` owns `/schem`; `src/text.rs` centralizes EN/AR `Text` builders with English fallbacks.

```bash
# After editing rust/schem-core (never edit mods/schem_planner/src/schem_core directly):
python3 tools/sync_schem_core.py
python3 tools/sync_schem_core.py --check

python3 tools/test_schem.py
python3 tools/test_tooling.py
python3 tools/smod.py check schem_planner --strict-pin
python3 tools/smod.py build schem_planner
python3 tools/smod.py catalog
```

With stable Rust + Clippy on a PC (Linux/macOS), run the same host preflight Mods CI runs — it stages a temporary copy against the pinned Starling `7a34d592` source tree (no NDK or game assets needed) and runs `cargo check`, `cargo test` and `cargo clippy -D warnings`:

```bash
python3 tools/native_sdk_check.py run --mod schem_planner
```

See [Engine notes](../../docs/ENGINE_NOTES.md#how-compile-v2-stages-a-native-mod), [Schematic toolkit documentation](../../docs/SCHEMATICS.md) and [Adding a mod](../../docs/ADD_MOD.md).

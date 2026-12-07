# Schematic Build Planner

`schem_planner` · `native` · v`0.3.0` · `side = "both"` · **[Arabic guide](README_AR.md)**

Touch-first, English/Arabic build planner and **Litematica-style world hologram** for Starling Preview on Android: true block-state ghost models, five-color live verification, layer guides, material math and placement transforms — with **no automated block placement in public/community builds** and no world-editing shortcut.

| Field | Value |
| --- | --- |
| **Target** | Starling Preview 8 (`preview-2026.12.05`) · Minecraft Java `26.3` · Sunrise `7a34d592` |
| **Status** | `experimental` (v0.2.x planner verified via Compile v2 on Android ARM64; v0.3.0 hologram packaged + host-SDK CI-gated, pending on-device visual verification) |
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
- **Renders a Litematica-style hologram in the world:** real game `ModelRef`s for each transformed palette state drawn as translucent copies (`Follow layer` / `All layers` / `Off`), block-emission-aware light, conservative interior face culling only between full opaque non-block-entity cubes, plus a 12-edge placement box, single-layer plane guides and RGB origin axes (at most 23 depth-tested lines).
- **Verifies as you build with Litematica's five colors:** **missing** (`#33B3E6`), **wrong block** (`#FF3333`), **wrong state** (`#FF9010`), **extra** (`#FF4CE6`) and **correctly placed** (`#11FF11` as a faint `0x20`-alpha shell at the default 30% overlay opacity, or `Hidden`). Build properties such as `facing`, `half` and slab `type` are checked through `schem_core::verify::classify_power`, while neighbor-driven / redstone-on-off properties (`waterlogged`, fence/pane/wall connections, stair `shape`, `lit`, `powered`, `power`) do not create false mismatches; `structure_void` cells are ignored.
- **Built for phone budgets:** `16³` section cache (default 64 sections), at most **4 sections / 4,096 world reads / 512 detailed checks per client tick**, **zero world reads or file I/O inside the render hook**, nearest-first radius (96 blocks), model (4,096) and quad (4,096) frame caps, ≤150,000 unique indexed cells, and coalesced block/chunk invalidation for singleplayer, LAN and remote clients.
- **Exports build plans:** `/schem export [json|md|tsv]` writes canonical **`schem.plan.v1`** JSON, Markdown, or spreadsheet TSV to `config/schematics/exports/<name>.plan.<ext>` with a tap-to-copy path button.

## Public-build safety guarantee

- Every `/schem` usage registers at **permission level 0** and manages only the calling player's personal planner state.
- The mod **never** places, breaks or rotates blocks in the world, never gives items, never teleports, and never invokes `/setblock`, `/fill`, `/clone` or `/give`.
- World and inventory access is read-only (`LevelRef::block_state`, `LevelRef::brightness`, `block_changed` observation, `PlayerRef::with_inventory`). You gather and place every block yourself in Survival or Creative.
- **No automated block placement** (no printer / easy-place) ships in public or community builds. The hologram submits only client visual geometry (`ModelInstance` copies, `WorldQuad` highlights, `WorldLine` guides) through `submit_custom_geometry`; the optional `schem_planner:holo` payload carries only file name + hash, transform, layer/display flags and capped edit coordinates — never block writes or item grants.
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
| `/schem holo` | Hologram touch panel: mode, placed tint, box, alpha `−/+10`, radius `−/+16`, defaults, redraw, verify and color legend |
| `/schem holo [layer\|all\|off\|toggle\|default]` | Set/cycle hologram mode for this session (`default` follows Options > Mods) |
| `/schem holo placed [faint\|hidden\|default]` · `/schem holo box [on\|off\|default]` | Toggle or set correctly-placed tint / placement & layer outlines |
| `/schem holo alpha <0\|12..95>` · `/schem holo radius <0\|16..256>` | Session ghost opacity (%) / draw radius in blocks (`0` = use Options > Mods default) |
| `/schem holo reset` · `/schem holo refresh` | Clear session hologram overrides / queue a fresh live-world check of cached sections |
| `/schemholo` · `/schemholo reload` · `/schemholo clear` | Client-only diagnostics (channel, file/dimension, indexed cells, resolved models, cached sections, last-frame counts, client folder), re-read client file/cache, or clear section cache |
| `/schem verify` | Re-scan the current layer (bounded) and report placed / remaining counts |
| `/schem export [json\|md\|tsv]` | Write `schem.plan.v1` JSON / Markdown / TSV to `config/schematics/exports/` |

> **Brigadier note:** file names are `string` arguments, so quote names containing spaces (`/schem load "oak house.litematic"`). Colon-separated layer tokens (`"single:70"`, `"range:64:68"`) are accepted when quoted, while buttons use unquoted `/schem layer at <Y>` and `/schem layer range <min> <max>` so vanilla command parsing always succeeds.


## Hologram & five-color verifier

Loading a schematic (`/schem load …` or join restore) immediately sends a typed `HoloSync` snapshot to your client and turns the hologram on in **Follow layer** mode. The `/schem` info panel and `/schem layer` / `/schem origin` panels include a **`[Hologram]`** button.

| Verifier state | Default RGB | Overlay alpha (at 30%) | Meaning |
| --- | --- | --- | --- |
| Missing | `#33B3E6` | `0x4C33B3E6` | Wanted block is absent (air or a replaceable block such as short grass); ghost model + blue shell |
| Wrong block | `#FF3333` | `0x4CFF3333` | A different non-replaceable block occupies the cell; wanted ghost model + red shell |
| Wrong state | `#FF9010` | `0x4CFF9010` | Right block, different build property (for example `facing`, `half`, slab `type`, axis); wanted ghost model + orange shell |
| Extra | `#FF4CE6` | `0x4CFF4CE6` | Non-replaceable world block where region precedence explicitly wants air (`structure_void` is never flagged) |
| Placed | `#11FF11` | `0x2011FF11` | Exact wanted state (or matching block when the state is unknown to this game); faint green shell in `Faint` mode, untouched in `Hidden` mode |

- **Singleplayer / LAN host:** the integrated server and your client share the same `config/schematics/` directory, so loading once is enough. Block edits and chunk loads are observed server-side, coalesced for up to 4 ticks, and sent as at most 48 positions / 12 chunks (or one `full` flag on overflow).
- **Dedicated / remote server:** keep an identical copy of the `.litematic` / `.schem` / `.nbt` / `.schematic` file in **your own device's** `config/schematics/`. The server sends only the file name, FNV-1a hash and placement state, so no schematic bytes stream over the wire on every edit. If the client file is missing or its bytes differ, you get one localized chat notice (HUD and materials keep working); run `/schemholo` for the exact client folder, then `/schemholo reload` after copying.
- **Reloading the same file at the same origin** allocates a new `load_id`, so the client re-reads the file once even if its name and coordinates did not change.
- **Dimension changes & resource reloads:** models re-resolve on `client_setup` and `client_resources_reloaded`; cached sections re-key on level load. Starling fires `level_load(new)` before `level_unload(old)` during dimension travel, so only unloading the *active* level drops the synced placement; returning to the placement's dimension re-validates nearby sections.
- **Known game-model limits:** block entities with special render sub-parts (chests, signs, beds, …) ignore per-copy tint/hidden-face masks inside those sub-parts; their verifier face quads still show exact status. Unloaded chunks never load just for the hologram: wanted non-air cells there render with fallback light until the chunk arrives, then `chunk_load` dirties resident sections.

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
| **Hologram:** Hologram mode | Follow layer | `Follow layer`, `All layers`, `Off`; `/schem holo` overrides per session |
| **Hologram:** Correctly placed blocks | Faint green | `Faint green` (`0x2011FF11` at 30% overlay) or `Hidden`; `/schem holo placed` overrides |
| **Hologram:** Placement & layer outlines | On | Box + active-layer plane guides + RGB origin axes (≤ 23 lines); `/schem holo box` overrides |
| **Hologram:** Ghost model opacity | 45% (12–90%) | Stays above `translucent_moving_block`'s `<0.10` alpha discard floor; `/schem holo alpha` (12–95) overrides |
| **Hologram:** Verifier face overlay | 30% (0–80%) | Litematica default 30% → `0x4C` mismatch / `0x20` placed alpha; `0` hides face overlays |
| **Hologram:** Hologram radius | 96 blocks (16–192) | Distance to `16³` section boxes; `/schem holo radius` (16–256) overrides; `Extra` air probes cap at 64 |
| **Hologram:** Max ghost copies / frame | 4,096 (256–16,384) | Nearest sections submit first when capped |
| **Hologram:** Max overlay quads / frame | 4,096 (256–32,768) | Nearest sections submit first when capped |
| **Hologram:** Max cached sections | 64 (4–256) | Resident `16³` batches; older resident sections re-check round-robin every 40 ticks once ≥ 200 ticks old |
| **Hologram:** Cull interior full-cube faces | On | Only between two `is_solid_render` non-block-entity ghost cubes; slabs/stairs/glass/leaves keep faces |
| **Hologram:** Highlight extra blocks | On | Checks non-replaceable blocks where regions explicitly want air |
| **Hologram:** Five verifier colors | `#33B3E6` · `#FF3333` · `#FF9010` · `#FF4CE6` · `#11FF11` | Live RGB pickers for missing / wrong block / wrong state / extra / placed |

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
- **Hologram not visible:** run `/schem holo` and check mode is not `Off`, you are in the placement's dimension, and you are within `Radius` blocks of the schematic. On a remote server run `/schemholo`: `Channel: no` means the client or server rejected the optional channel; a `Client load issue` line names the client folder or file mismatch.
- **Ghost too faint / overlays too strong:** lower `Verifier face overlay` (e.g. `15–20%`) while keeping `Ghost model opacity` around `45–60%`, or set `Correctly placed blocks` to `Hidden` so finished blocks disappear from the overlay.
- **Low FPS on a huge schematic:** switch `/schem holo layer` (or `Single` layer mode), reduce `Hologram radius` to `48–64`, `Max ghost copies` to `1,024–2,048` and `Max cached sections` to `16–32`; `/schemholo` shows whether the per-frame cap was hit.
- **Personal sidebar missing:** another world scoreboard packet can reclaim the ordinary sidebar slot; run `/schem hud` or `/schem` to re-send your personal sidebar.

## Architecture & development

`rust/schem-core` is the single source of truth. Starling's native builder refuses path dependencies that escape the `.smod`, so [`tools/sync_schem_core.py`](../../tools/sync_schem_core.py) copies the core sources, `LICENSE` and `NOTICE` into `src/schem_core/` and generates a concrete, `[workspace]`-free, **dependency-free** `src/schem_core/Cargo.toml` (`default = []`, `flate2-backend = []`).

- Desktop `schem-core` defaults to `flate2-backend` (`flate2` with `rust_backend`); the `.smod` build disables default features and decodes RFC 1950 / 1951 / 1952 through `schem_core::inflate` (safe Rust, `#![forbid(unsafe_code)]`).
- `schem_core::plan` owns game-independent placement plans, stack/shulker math, gather summaries, `schem.plan.v1` exporters and bounded TSV state encoding.
- `src/session.rs` bridges live `mod_api` registries, inventory reads, layer progress, personal HUD and non-draining `HoloSync` snapshots (`commit_holo_sent` clears edit queues only when `refresh` still matches).
- `src/holo_core.rs` is game-independent: layer/display modes, verifier fact classification, exact Litematica alpha math, `SectionPlan` region-order indexing, `TickBudget` / `DrawBudget`, shell faces, guide edges, FNV-1a and the validated `Wire` `HoloSync` schema.
- `src/holo.rs` owns `HoloHub` (frozen `ToClient<HoloSync>` token + `Arc<Mutex<ClientHolo>>`), main-thread client file/palette/section extraction and budgeted render submission, plus `/schemholo` diagnostics.
- `src/commands.rs` owns `/schem` and `/schem holo`; `src/text.rs` centralizes EN/AR `Text` builders with English fallbacks across **215** paired `en_us` / `ar_sa` keys.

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

**Stage 4 attribution:** `src/holo.rs` and `src/holo_core.rs` are original Starling `mod_api` code (MIT). They match Litematica's documented five verifier colors, alpha conventions and property semantics via `schem_core::verify` without copying any Litematica Fabric renderer code, mixins or assets; Litematica is an official mod by **masa (maruohon)** and **Sakura-Ryoko** (see [NOTICE](NOTICE)).

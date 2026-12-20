# Litematica

`schem_planner` · `native` · v`0.6.2` · `side = "both"` · **[Arabic guide](README_AR.md)**

> **Unofficial Starling port inspired by Litematica — not affiliated with masa.** Formerly titled *Schematic Build Planner*. Since v`0.3.5` the mod's display name is simply **Litematica** (with the **LM** icon and full **`/litematica …`** mirror added in v`0.3.4`; `/schem …` also works), while the package id stays **`schem_planner`** (`schem_planner.smod`, `libschem_planner.so`, `schem_planner:*` channels) so it updates **in place** over v0.3.1–v0.3.5 without installing a duplicate mod or losing saved placements. v`0.3.6` keeps `schem_planner:holo` v3, `schem_planner:control` v2 (14 actions), `schem_planner:easy` v1 and `schem_planner.state*` unchanged.

Touch-first, English/Arabic build planner and **Litematica-style world hologram** for Starling Preview on Android: true-colour block-state ghost models, **Models / Balanced / Full** five-color verification, a single-layer floor ring, feet & ground alignment, a tidy `/litematica` (`/schem`) touch panel, a short phone HUD (≤ 15 lines) with plain `have/total` rows, rebindable vanilla **Controls** (`/schemkeys`), **Easy Place ON by default** (per-session `/schem easy off` opt-out) that puts the exact needed block + facing straight onto the aimed ghost cell on Use without placing your held block first, and an **opt-in (default OFF per player) Survival-fair auto-placer** with **wrong-block replacement (default ON)** and quiet once-per-stall pause notices that uses real plain carried items — even with an empty hand — mines wrong blocks at real vanilla speed, and commits each placement in one rollback-safe transaction.

| Field | Value |
| --- | --- |
| **Target** | Starling v0.9.2 (`4dd6385`) · Minecraft Java `26.3` |
| **Status** | Pinned to **Starling v0.9.2** (`4dd6385`) and CI-gated against that exact `sunrise-mod-api`. **v0.4.0** was verified in-game on Starling v0.9.1 (Android ARM64, Compile) before the pin moved; every release since is compiled by the device's own Compile, which is the only compiler this project has. |
| **Package** | [`dist/schem_planner.smod`](../../dist/schem_planner.smod) |
| **Runtime dependencies** | `sunrise-mod-api` + vendored `schem-core` (safe Rust, **zero crates.io packages**) |
| **Localization / tests** | **473** paired `en_us` / `ar_sa` keys · **214** mod unit tests + **40** tooling tests (`SchemPlannerGateTests`) |
| **License / credits** | [MIT](../../LICENSE) · [NOTICE](NOTICE) |

## Which build: v0.9.2 or Preview 8

A native mod is compiled against the exact Starling it runs on, so there is one package per Starling. Both are **v0.6.2** and identical apart from that pin.

| Your Starling | Download |
| --- | --- |
| **v0.9.2** (stable, current) | [`dist/schem_planner.smod`](../../dist/schem_planner.smod) |
| **Preview 8** (`preview-2026.12.05`) | [`dist/preview/schem_planner-preview8.smod`](../../dist/preview/schem_planner-preview8.smod) |

Install the one that matches your Starling, then **Options > Mods > Compile**. If you install the wrong one, Compile fails at build time and the mod lists itself as not built — nothing is written to your world.

## Works on servers without the mod (v0.5.0, one-tap since v0.5.1)

Normal play builds the hologram on the **server**: that is what lets Easy Place and auto-place answer for you, but it means the mod must be installed on the server too.

Since **v0.5.0** you can also just **look**: `/schemlocal load <file>` reads a schematic from **your own** `config/schematics/` and draws the ghost build **on your phone only** — the same idea as a Bedrock holoprint. On that path:

- **Nothing is placed for you.** Easy Place and auto-place are forced off, and no packet is sent and nothing is written to the world.
- You place the blocks **by hand**, using the ghost as the guide.

**You do not need to know any folder.** Put the file in `config/schematics/`, then type `/schemlocal` **on its own**: the mod lists the files it actually found, each one a `[Load]` button. Tap it and the ghost appears. If the folder is empty, the reply prints the exact path as a tap-to-copy button.

| Command | What it does |
| --- | --- |
| `/schemlocal` | **Start here.** Lists the schematic files on this phone as one-tap buttons |
| `/schemlocal load <file>` | Draw a file from your `config/schematics/` at your feet, on this client only |
| `/schemlocal layer <y\|here>` | Show one layer, or move the build to your feet |
| `/schemlocal pos <x> <y> <z>` | Move the ghost to exact coordinates |
| `/schemlocal rotate` | Turn the ghost 90° |
| `/schemlocal off` | Clear the client-side ghost |

The complete server-side feature set (Easy Place, auto-place, live `have/total` materials) still needs the mod on the server.

## What it does

- **Imports four schematic formats** from `config/schematics/`: Litematica `.litematic` v1–v7 (straddling palettes, negative region sizes, multi-region), Sponge `.schem` v1–v3, vanilla structure `.nbt`, and MCEdit 1.12 `.schematic`, whether gzip, zlib, or uncompressed NBT.
- **Counts what you actually bring:** live game-registry item resolution (`Block.asItem`, crop/stem seed mapping, standing/wall variants, fluid buckets), real `Item.maxStackSize` (16 for ender pearls, 1 for water buckets, modded overrides), localized `hoverName` labels, `stacks + remainder`, **27-slot shulker boxes**, and **54-slot double chests**.
- **Separates Total / Carried / To gather:** reads main inventory + hotbar + offhand, caps useful carried items at what the scope needs, and computes remaining shulkers after what you already carry.
- **Readable true-colour holograms:** real game `ModelRef`s for each transformed palette state drawn as translucent copies (`Follow layer` / `All layers` / `Off`, **60%** default opacity), block-emission-aware light, conservative interior model-face culling only between full opaque non-block-entity cubes, and **three tint modes** (`Models`, **`Balanced` default**, `Full`) so unbuilt walls keep their true block colours instead of drowning in cyan.
- **Single-layer floor ring instead of a `Y+1` box:** `Off` / **`Layer` ring (default)** / `Box`. The default draws one 4-edge ring on the active layer's block-floor `Y` plus 3 RGB origin axes (7 lines, or 11 for a two-plane range; in `All` mode it follows your tracked/focus `Y`). `Box` adds the 12-edge placement box (at most 23 depth-tested lines).
- **Feet- & ground-aware placement:** `/schem layer here`, `~`, `~+N` and `~-N` use your **feet block `Y`**; **`[At feet]`** jumps to your layer, **`[Build at feet]`** moves the origin to your feet, and **`[On ground]`** (`/schem origin ground [-16..16]`) finds the walkable surface within `+2 / -16` blocks and aligns the schematic's **lowest non-empty layer** onto it (empty bottom layers included).
- **Tidy one-screen `/schem` touch panel:** shared by `/schem` and `/schem holo`, grouped into short rows that do not wrap awkwardly on phones: layers → placement (`[Build at feet]`, `[On ground]`, move/rotate/mirror) → look (`[Holo]`, `[Tint]`, `[Frame]`, `[Placed]`) → build (`[Easy: …]`, `[Hold: …]`, `[Auto: …]`, `[Place once]`) → info (`[Materials]`, `[Verify]`, `[HUD]`, `[HUD: Compact|Full]`) → file (`[Files]`, `[Details]`, `[Unload]`). `[Details]` keeps `[Ground -1]`, `[Export]`, alpha/radius sliders, defaults, redraw and diagnostics. Loading a file sends just **3 chat lines**: `Loaded …`, an Easy hint, and `[On ground] [Build at feet] [Easy: …] [Materials] [Panel]`.
- **Short, plain compact HUD (default ON):** `Y=<y>` (`placed/total %`), then **one** `Need` row showing units still to gather and folding remaining shulkers into its label (`Need · 18 sh`, or `Need All · 18 sh` when the material scope differs from your layer), an optional `Auto` row in plain words (`Manual`, `No neighbor`, `Move closer` — never `Fluid/NBT`), then **4** top-needed items by default (`1–9` in Settings) shown as **`have/total`** (`0/46`, `10/46`, `46 ✓`) — never `have/remaining` (`10/36`) or `39×64+34` stack strings. Everything stays within **15 sidebar lines**. In `All` layer mode, `[Items: All|Y=…]` / `/schem hud items [layer|all]` switches material math between the whole build and only your tracked `Y` layer.
- **Fast live progress:** one bounded scan of at most **8,192 non-air cells** runs when entering a layer; afterwards `block_changed` updates counts in **O(1)** from `old` / `new` states inside the placement AABB — no per-tick world scans. Overlap-exact multi-region counting uses union-find over touching region boxes (later non-air regions win, air skips, `structure_void` removes).
- **No hologram blink on block placement:** auto-place and Easy Place mark only touching `16³` sections dirty (no full-cache epoch wipe), small edit batches (≤ 8 positions) flush on the next server tick, dirty sections rebuild **first** within the 4-section / 4,096-read tick budget, and `submit` keeps drawing matching-key cached batches until the rebuilt section swaps in atomically (stale-while-revalidate). Remote-client local rebuilds suppress the server's coalesced dirty echo for 30 ticks; integrated singleplayer / LAN worlds update directly from `HoloSync.dirty`.
- **Easy Place — one click places the needed block (ON by default since v0.3.6):** load a schematic, keep the hologram visible and start building right away; opt out per session with **`/schem easy off`**, re-enable with **`/schem easy on`** or **`[Easy: …]`**, and switch tap-vs-hold per session with **`/schem easy hold`** or **`[Hold: …]`**. Aim at a missing ghost cell and press **Use / touch Place** — or hold it (`Easy Place: hold Place to keep building`, default On) — and the **closest missing wanted cell along your look ray** is placed directly with its **exact schematic `BlockState`** (stairs facing/half, slabs, logs axis, doors, beds) from plain items anywhere in hotbar / offhand / main inventory (**empty hand OK**), never placing the wrong held block first and **never breaking** an existing wrong block (see [Easy Place](#easy-place-one-click-on-by-default)).
- **Opt-in Survival-fair auto-placer (default OFF) + wrong-block replacement (default ON) — read the warning first:** many servers forbid automation like this. It is OFF until you type `/schem auto on`, it is this project's own code (not Litematica Printer's), and `/schemlocal` — the client-only ghost — never places anything at all. Use it only where you are allowed to, and treat a ban as your own risk. ** `/schem auto on`, `/schem auto replace [on|off|toggle|default]`, `/schem place once`, bounded per-tick work, real pristine inventory items from anywhere in `0..35` / `40` (empty main hand is fine), vanilla dig progress / cracks / harvest-tool / drop / reach / veto checks, and **one atomic `host.transaction` per placement** (see [Survival-fair auto-placer](#survival-fair-auto-placer-opt-in)).
- **Customizable Controls + full touch parity:** 14 quick actions registered under **Options > Controls > Litematica**, editable there or with **`/schemkeys`**, sent as closed, rate-limited `schem_planner:control` v2 actions — every action also has a `/schem` command and chat button.
- **Remembers your placement (never auto-place):** per-player origin, rotation, mirror, dimension and layer mode are saved to `config/schematics/schem_planner.state.tsv` (`schem_planner.state.v1`, debounced + atomic rename) and restored on join when the file is still present in the same dimension. Auto-place `enabled` is deliberately never persisted.
- **Exports build plans:** `/schem export [json|md|tsv]` writes canonical **`schem.plan.v1`** JSON, Markdown, or spreadsheet TSV to `config/schematics/exports/<name>.plan.<ext>` with a tap-to-copy path button.

## Fair-play & safety guarantee

- Every `/schem` usage registers at **permission level 0** and manages only the calling player's personal planner state.
- **Never gives or fabricates items, never teleports**, and never invokes `/setblock`, `/fill`, `/clone` or `/give`. No client world-mutation packets are sent. Placements always commit through the **server's** journalled `host.transaction`; wrong-block replacement (optional, default ON) breaks only via `player.destroy_block(pos, into_inventory = true)` after vanilla dig-time, hardness ≥ 0, non-block-entity, `block_interaction_range` reach, border, harvest-tool, `break_canceled` and `place_canceled` gates pass. Block entities, bedrock/unbreakable states and `Extra` cells where the schematic wants air are never broken.
- **Easy Place starts ON and is server-verified:** `Allow Easy Place (one-click placement)` (default On) is the master switch; each session follows `Easy Place enabled by default` (**On** since v0.3.6) until `/schem easy off`, `[Easy: …]` or the `toggle_easy` binding opts out for that session (never persisted). Turning the policy off clears per-session overrides back to Settings. The client sends only `{pos, face, load_id}` over optional `schem_planner:easy` v1 and cancels its own Use click **only** after that send is accepted (no wrong held-item prediction, no chest behind a ghost opened, no offhand double-click). Vanilla-only servers, disconnects and send backpressure leave normal right-click untouched. The server re-checks your session state, ≥2-tick pacing, `load_id`, visible layer, dimension, `min(Auto-place reach, block_interaction_range)` + look-ray consistency and live `Missing` status, then runs the same `place_missing_candidate` → `commit_one` transaction as auto-place. Wrong blocks are **never** broken by a click (`Easy Place: wrong block here - break it or use /schem auto on`).
- **Auto-place is opt-in:** `Allow Survival auto-place` in Options is the server/host master switch (default On); each player's placer still starts **OFF**, is never restored on join, and stops on transform (origin / rotate / mirror / nudge), dimension change, unload, logout, or mod/policy disable.
- **Only real plain items:** renamed, enchanted, damaged, filled-container or NBT-patched stacks are never consumed or stripped. Creative (`has_infinite_materials`) still requires at least one real plain matching stack and consumes zero items.
- **The hologram is purely visual:** `submit_custom_geometry` submits only `ModelInstance` copies, `WorldQuad` highlights and `WorldLine` guides. `schem_planner:holo` v3 adds `easy_on` / `easy_hold` / `easy_reach` to file name + hash, transform, layer/tint/frame flags and capped edit coordinates (`same_geometry` ignores them, so toggling Easy Place never rebuilds or blinks geometry); `schem_planner:control` v2 carries only a closed `ControlAction` discriminant (14 actions); `schem_planner:easy` v1 carries only `pos`, `face` and `load_id` — never an item id, count, block state or command string.
- Unknown blocks from uninstalled mods are reported explicitly under **Unresolved** rather than silently dropped.

## Install on Android

1. Download [`dist/schem_planner.smod`](../../dist/schem_planner.smod) (or build it from source below).
2. Open it from **Downloads** / your file manager with **Starling Preview**.
3. In **Options > Mods**, enable **Litematica**, tap **Compile**, and wait for `libschem_planner.so` (Android **ARM64** + internet required). Because the crate uses only the game SDK and its vendored `schem-core`, Compile v2 stages no third-party crates.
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
3. In chat run **`/schem list`** and tap **`[Load]`** next to a file, or type **`/schem load "my house.litematic"`**. With no coordinates, the origin is your current block position; use `/schem load <file> <x> <y> <z>` (including `~ ~ ~`) to place it elsewhere, then **`[On ground]`** in `/schem` to sit its lowest non-empty layer on the terrain.

## `/schem` / `/litematica` commands

Every `/schem …` row below is also registered under **`/litematica …`** (for example `/litematica list`, `/litematica easy on`, `/litematica auto replace off`, `/litematica origin ground`) through the same handlers at permission level **0**. Generated chat buttons intentionally keep `/schem …` so v0.3.3+ players can click each other's panels.

| Usage | Action |
| --- | --- |
| `/schem` · `/schem holo` | **Identical one-screen unified touch panel**: layer `Y` progress, scoped + all-layer material totals, and short tappable rows for layers / placement / look / **`[Easy: …]` + `[Hold: …]`** / auto / `[Place once]` / HUD / materials / files (`[Ground -1]` & `[Export]` under `[Details]`) |
| `/schem info` | Full text summary (author, format, DataVersion, bounds, transform, items, unresolved, overlaps, hologram) above the same unified panel |
| `/schem help` | Localized quick-start guide and fair-play note |
| `/schem folder` | Exact on-device `config/schematics` path + `[Copy path]` + Android import instructions |
| `/schem list [page]` | Paginated files with size and tappable `[Load]` buttons |
| `/schem load <file> [x y z]` | Load at your feet or at `block_pos` (supports `~` / `^`), then show a 3-line quick start: Easy hint + `[On ground]` `[Build at feet]` `[Easy: …]` `[Materials]` `[Panel]` |
| `/schem unload` | Stop auto-place, unload placement and clear your personal sidebar |
| `/schem materials [all] [page]` | `Total / Carried / To gather` with real stacks and shulker counts for the current layer scope, or `all` layers |
| `/schem sort` | Cycle material sort: most left to gather → largest total → item ID |
| `/schem layers [page]` | Non-empty world `Y` layers with block/item totals and `[View]` buttons |
| `/schem origin` | Nudge pad (`±X`, `±Y`, `±Z`), step-size buttons, `[Origin here]` and ground buttons |
| `/schem origin here` · `/schem origin set <pos>` | Move origin to your feet block or explicit `block_pos` (layer anchor shifts with `Y`; stops auto-place) |
| `/schem origin ground [dy]` | **`[On ground]`**: find walkable surface `Y` within `+2` up / `-16` down of your feet and align the lowest non-empty schematic layer to `surface + dy` (`dy` in `-16..16`, default `0`; `[Ground -1]` = `-1`) |
| `/schem origin move <dx> <dy> <dz>` · `/schem step <1..64>` | Relative origin nudge / set touch-pad step size |
| `/schem rotate [0\|90\|180\|270\|cw\|ccw\|next\|prev]` | Rotate property-aware block states around the origin (no argument = +90°) |
| `/schem mirror [none\|flip-z\|flip-x]` | Mirror across Z (left/right) or X (front/back) with property updates (no argument cycles) |
| `/schem layer` | Layer panel: `[Prev]`, `[At feet]`, `[Next]`, `±5`, mode buttons and layer check |
| `/schem layer <all\|single\|above\|below\|range\|here\|~\|~+N\|~-N\|Y\|next\|prev>` | Set layer scope; `here`, `~` and `~±N` resolve against your **feet block `Y`** (quoted `"single:~+1"`, `"above:~0"`, `"range:~:~"`-style relative tokens also work) |
| `/schem layer at <Y>` · `/schem layer range <min> <max>` · `/schem layer step <delta>` | Jump to world `Y`, set an inclusive range, or step layers (skips empty layers by default) |
| `/schem hud [off\|sidebar\|actionbar\|both\|default]` | Cycle or set your personal HUD override (`default` follows Options > Mods) |
| `/schem hud compact [on\|off\|default]` | Toggle compact sidebar rows (`Y=…` + one `Need` / shulker row) vs full `Layer` / `Placed` / `Scope` rows for this session |
| `/schem hud items [layer\|all]` | In `All` layer mode, gather HUD materials for the tracked `Y` layer only or the whole build |
| `/schem holo [layer\|all\|off\|toggle\|default]` | Set/cycle hologram mode for this session (`default` follows Options > Mods) |
| `/schem holo tint [models\|balanced\|full\|default]` | Cycle or set verifier tint (**`balanced`** by default; no argument cycles Models → Balanced → Full) |
| `/schem holo frame [off\|layer\|box\|default]` | Cycle or set guide frame (**`layer`** ring by default; `/schem holo box [on\|off\|layer\|default]` remains a v0.3.0 compatibility alias) |
| `/schem holo placed [faint\|hidden\|default]` | Correctly-placed shell style (**`hidden`** by default; `faint` draws green only when tint ≠ `models`) |
| `/schem holo details` | `[Details]` / `[Less]` toggle: expands alpha `−/+10`, radius `−/+16`, defaults, redraw and `/schemholo` diagnostics (expanded `/schem` also includes the full `/schem info` summary) |
| `/schem holo alpha <0\|12..95>` · `/schem holo radius <0\|16..256>` | Session ghost opacity (%) / draw radius in blocks (`0` = use Options > Mods default) |
| `/schem holo reset` · `/schem holo refresh` | Clear session hologram overrides / queue a fresh live-world check of cached sections |
| `/schemholo` · `/schemholo reload` · `/schemholo clear` | Client-only diagnostics (channel, file/dimension, indexed cells, resolved models, cached sections, last-frame counts, client folder), re-read client file/cache, or clear section cache |
| `/schem auto [on\|off\|toggle\|status]` | Show auto status + Replace wrong state/count + `[Turn ON]` / `[Turn OFF]` / `[Replace: …]` / `[Follow Settings]` / **`[Easy: …]`** / `[Place once]` / interval / burst buttons, or opt in/out (**OFF** by default) |
| `/schem easy [on\|off\|toggle\|default\|status]` | Show **Easy Place** status (Hold Use + placed count) with `[Easy: …]` / `[Hold: …]` / `[Follow Settings]` / `[Auto panel]` / `[Panel]` buttons (no argument or `status`), or opt out/in for this session (**ON** by default since v0.3.6; `/schem easy off` opts out; `default` follows Options > Mods > Auto-place > Easy Place enabled by default) |
| `/schem easy hold [on\|off\|toggle\|default]` | Per-session hold-to-build override sent via `HoloSync.easy_hold` (no argument / `toggle` flips it; `default` follows Options > Mods, which defaults to **ON**) |
| `/schem auto replace [on\|off\|toggle\|default]` | Override **Replace wrong blocks** for this session (`default` follows Options > Mods > Auto-place, which defaults to **ON**); turning it off cancels any active dig, clears its crack overlay and restores an auto-selected hotbar slot |
| `/schem auto interval <1..20>` · `/schem auto burst <1..4>` | Per-session pass spacing in ticks (default `2`) and max single-block transactions per pass (default `1`) |
| `/schem place once` | Immediately attempt **one** fair transactional placement without enabling continuous auto-place |
| `/schemkeys [list]` · `/schemkeys bind <action> <key> [mods]` · `/schemkeys reset <action\|all>` | Client Controls helper: list all 14 bindings with `[Reset]` buttons, rebind (`b`, `f5`, `pgup`, `mouse:left`, `none` for unbound; `shift` / `ctrl+alt` modifiers), or reset saved `sunrise-mods.txt` bindings |
| `/schem verify` | Re-scan the current layer (bounded) and report placed / remaining counts |
| `/schem export [json\|md\|tsv]` | Write `schem.plan.v1` JSON / Markdown / TSV to `config/schematics/exports/` |

> **Brigadier note:** file names are `string` arguments, so quote names containing spaces (`/schem load "oak house.litematic"`). Colon-separated layer tokens (`"single:70"`, `"range:64:68"`, `"single:~+1"`) are accepted when quoted; buttons use unquoted `/schem layer at <Y>`, `/schem layer range <min> <max>` and `/schem layer here` so vanilla parsing always succeeds.

## Hologram tint, guide frame & five-color verifier

Loading a schematic (`/schem load …` or join restore) sends a typed `HoloSync` **v3** snapshot (`tint_mode`, `frame_mode`, `focus_y`, `easy_on` / `easy_hold` / `easy_reach`) to your client and turns the hologram on in **Follow layer** + **Balanced** tint + **Layer ring** frame. `/schem` and `/schem holo` open the same one-screen panel; **`[Details]`** (`/schem holo details`) expands opacity/radius sliders and diagnostics, and **`[Less]`** collapses back.

### Tint modes (`/schem holo tint`)

| Tint | Ghost models | Missing cyan shell | Wrong block / state & extra shells | Placed shell |
| --- | --- | --- | --- | --- |
| `models` | True colour | None | None | None |
| **`balanced` (default)** | True colour | **None** (no cyan wash over unbuilt walls) | Red / orange / magenta | Only if `Placed = Faint` |
| `full` | True colour | Cyan (`44/76` of slider alpha, e.g. `0x2C33B3E6` at 30%) | Red / orange / magenta | Only if `Placed = Faint` |

Two-pass section extraction classifies each active wanted cell once, stores drawn statuses in `vis_by_pos`, and culls **shared faces between equal-status neighbours** (`tint_shell_faces`) with zero extra world reads, so translucent shells no longer double-darken interior faces between e.g. two wrong blocks.

### Verifier colours

Slider defaults in v0.3.1 are **Ghost model opacity `60%`** and **Verifier face overlay `35%`**; the `ARGB` column below also shows Litematica's **30%** reference values for comparison.

| Verifier state | Default RGB | ARGB at 30% reference | Meaning |
| --- | --- | --- | --- |
| Missing | `#33B3E6` | `0x2C33B3E6` | Wanted block is absent (air or a replaceable block such as short grass); true-colour ghost model in every tint, cyan shell in `Full` only |
| Wrong block | `#FF3333` | `0x4CFF3333` | A different non-replaceable block occupies the cell; wanted ghost model + red shell in `Balanced` / `Full` |
| Wrong state | `#FF9010` | `0x4CFF9010` | Right block, different build property (`facing`, `half`, slab `type`, `axis`); wanted ghost model + orange shell in `Balanced` / `Full` |
| Extra | `#FF4CE6` | `0x4CFF4CE6` | Non-replaceable world block where region precedence explicitly wants air (`structure_void` is never flagged); `Balanced` / `Full` |
| Placed | `#11FF11` | `0x2011FF11` | Exact wanted state (or matching block when unknown to this game); faint shell (`32/76` alpha) only with `Placed = Faint` and tint ≠ `models`; **`Hidden` by default** |

Build properties are checked through `schem_core::verify::classify_power`: neighbor-driven / redstone-on-off properties (`waterlogged`, fence/pane/wall connections, stair `shape`, `open`, `lit`, `powered`, `power`) do not create false mismatches.

### Multiplayer, reloads & known model limits

- **Singleplayer / LAN host:** the integrated server and your client share the same `config/schematics/` directory, so loading once is enough. Block edits and chunk loads are observed server-side: small edit batches (**≤ 8 positions**, no chunk/full escalation) flush on the **next tick**, while larger batches coalesce up to 4 ticks, sent as at most 48 positions / 12 chunks (or one `full` flag on overflow). On the client, dirty sections rebuild before background streaming and matching-key cached sections keep drawing until swapped, so placing a block never blanks out its `16³` chunk.
- **Dedicated / remote server:** keep an identical copy of the `.litematic` / `.schem` / `.nbt` / `.schematic` file in **your own device's** `config/schematics/`. The server sends only the file name, FNV-1a hash and placement state, so no schematic bytes stream over the wire on every edit. If the client file is missing or its bytes differ, you get one localized chat notice (HUD, materials and server-side auto-place keep working); run `/schemholo` for the exact client folder, then `/schemholo reload` after copying.
- **Reloading the same file at the same origin** allocates a new `load_id`, so the client re-reads the file once even if its name and coordinates did not change.
- **Dimension changes & resource reloads:** models re-resolve on `client_setup` and `client_resources_reloaded`; cached sections re-key on level load. Starling fires `level_load(new)` before `level_unload(old)` during dimension travel, so only unloading the *active* level drops the synced placement; returning to the placement's dimension re-validates nearby sections.
- **Known game-model limits:** block entities with special render sub-parts (chests, signs, beds, …) ignore per-copy tint/hidden-face masks inside those sub-parts; their verifier face quads still show exact status. Unloaded chunks never load just for the hologram: wanted non-air cells there render with fallback light until the chunk arrives, then `chunk_load` dirties resident sections.

## Easy Place (one-click, on by default)

**Easy Place** (`/schem easy [on|off|toggle|default|status]`) is Litematica's `easyPlaceMode` behavior without placing a wrong block first. Since **v0.3.6** it starts **ON by default** (still gated by `Enable planner` + `Allow Easy Place`): load a file, keep the hologram on (`Follow layer` or `All layers`), **aim at a missing ghost cell**, and press **Use / the touch Place button**. Prefer manual placement? Run **`/schem easy off`** (or `/schem` → **`[Easy: On]`**, or bind `toggle_easy` in Controls / `/schemkeys bind toggle_easy <key>`); **`/schem easy on`** turns it back on.

1. **Closest first (`easyPlaceFirst`):** a bounded client voxel walk (≤ 24 steps, up to `min(6.0, effective reach + 0.5)` and never past the vanilla crosshair block) visits wanted cells in the active layer scope whose live client block is `Missing` (air or replaceable grass / snow layer / water) and picks the **nearest** one — including floating ghosts in air. A clicked support-face cell (`crosshair block + face`) or replaceable clicked cell is used when a short/exact-graze ray stops just before crossing into it; right-clicking an entity always keeps vanilla entity interaction.
2. **No wrong vanilla click:** when `schem_planner:easy` v1 is negotiated and a target is found, the client sends `EasyPlaceRequest { pos, face, load_id }` **outside** the hologram mutex and returns `Flow::Cancel` with `swing_hand = false` **only** when `token.send` is accepted. Cancelling main-hand Use also ends the offhand turn, so one press never places your held block or opens a container behind the ghost. With **Hold Use** On (default; `/schem easy hold off` or `[Hold: …]` changes it per session), held Use repeats at vanilla's 4-tick delay; with Hold Use Off, held repeats on a ghost target are swallowed without placing. Servers without the channel, disconnects and send errors fall through to vanilla Use.
3. **Exact block & orientation server-side:** the server ignores stale `load_id`s, enforces ≥ 2 ticks between requests per player, verifies policy + your session state, dimension, visible layer (`layer_mode.contains(y)`), `min(Auto-place reach, block_interaction_range)` AABB reach + look-ray consistency (`aim_consistent`), and re-classifies the live cell: already `Placed` is a no-op, `Unknown` chunk pauses, `Wrong` block/state is **refused without breaking** (`PlacePause::WrongPresent`), and `Missing` runs **`auto_place::place_missing_candidate`** with your clicked support face preferred (falling back to floor → sides → ceiling) into **`commit_one`**.
4. **Same fair-play guarantees as auto-place:** real plain stacks only (hotbar `0..8` → offhand `40` → main `9..35`; no renamed / NBT / damaged / container stacks; Creative needs ≥ 1 real plain stack and consumes 0; **empty main hand OK** without changing your selected slot), `update_from_neighbour_shapes`, no fluids / block entities / unresolved states / conflicting companions, `can_survive`, `is_unobstructed`, world border, `may_use_item_at`, `place_canceled`, and **one rollback-safe `host.transaction`** staging exact `BlockState` + stack shrink + deferred place sound + `StatType::Used` + main-hand swing. Committed base + companion cells call `mark_holo_pos` only (no full-cache wipe).
5. **Quiet feedback:** refusals appear on the action bar as `Easy Place: <reason>`, shown immediately for a new reason/item and throttled to once per **40 ticks** for an unchanged reason; success clears the notice.

> **Easy Place vs. `/schem auto`:** Easy Place places **only the cell you aim at** when you press/hold Use and **never mines** wrong blocks. `/schem auto on` is the separate hands-free placer whose **Replace wrong blocks** (default On) fairly digs red/orange cells at vanilla speed before placing.

## Survival-fair auto-placer (opt-in)

`/schem auto on` (or `/schem` → **`[Auto: Off]`**) opts **your player only** into bounded, server-side placement assistance. `/schem place once` (or **`[Place once]`**) runs a single-block pass without turning continuous mode on. It is **OFF by default**, never saved, and never creates items. **Replace wrong blocks** (Options > Mods > Auto-place, `/schem auto replace`) is **ON by default** so red wrong blocks and orange wrong states are fixed with your real items even while your main hand is empty.

### What must hold before anything is staged

1. **Policy & session:** planner enabled, `Allow Survival auto-place` enabled, active placement in your current dimension; transform changes stop auto-place until you re-enable it.
2. **Player & mode:** alive, **Survival or Creative** (`Spectator` and `Adventure` are refused) and `may_build` true.
3. **Layer window:** at most **4 non-empty layers** bottom-up (`Single` = that layer; `Range` / `Above` = lowest layers in scope; `Below(y)` = up to 4 layers ending at `y`; `All` starts at your tracked/focus `Y`).
4. **Border & reach:** target inside the vanilla world border; eye within `reach` (**default `4.5` blocks**, slider `2.0–5.0`) of **both** the target block AABB and the clicked support block AABB, and within `reach + 0.75` of the target centre. Neighbouring companion cells (lower door / tall plant `+Y`, bed head along `facing`) must also be close, clear, unobstructed and conflict-free with other wanted schematic cells.
5. **Missing cells place directly; Wrong cells use fair replacement:** `Placed` cells are skipped, `Missing` (air / replaceable grass / water) places directly, and `Wrong` cells (wrong block or wrong build state where a non-air block is wanted — never `Extra` air cells) enter the replacement pipeline when Replace wrong is On (or pause once with `WrongOff` + `[Replace: ON]` and `[Fix with auto]` buttons when Off). Fluids, block entities, companion halves (`half=upper`, `part=head`), unresolved items and unknown states are skipped. `update_from_neighbour_shapes`, `can_survive`, `is_unobstructed`, an adjacent non-air clicked support face, `may_use_item_at` (both target and support) and `player_place_canceled` must all pass.
6. **Real pristine items:** slots are searched hotbar `0..8` → offhand `40` → main `9..35` (armor `36..39` never counts). Stacks must match the item and carry **no** component patch or damage (no renamed / enchanted / filled shulker or bundle NBT). Multi-unit states such as double slabs reserve the exact `units` cost across stacks or place nothing; if only special/NBT stacks exist, the placer pauses with `only renamed / NBT stacks carried - bring plain items` instead of touching them. Creative still needs ≥1 real plain item and consumes `0`. Your **main hand may stay empty**: the placed block comes from any plain matching stack in hotbar / offhand / main grid without changing your held slot.

### Fair wrong-block replacement (Survival & Creative)

Before any dig starts, `start_replacement` verifies the wrong state is breakable (`destroy_speed >= 0`), has **no block entity**, is within `min(auto_reach, minecraft:block_interaction_range)` (AABB + centre cap), that its companion cell (if any) is clear, that you **already carry enough plain replacement items**, and that both `player.place_canceled` and `player.break_canceled` pass (a held `minecraft:debug_stick` refuses so dry-run checks never cycle its property).

- **Survival dig time:** one `MineTarget` per player accumulates `player.destroy_progress` each server tick in **integer millionths** (hardness, Efficiency, Haste/Mining Fatigue, break-speed attribute, water & on-ground penalties, block-part overrides and harvest hooks), broadcasts crack stages **`0..=9`** under a stable negative breaker id (`-0x4000_0001..=-2`) with an arm swing every 4 ticks, and caps one dig at **600 ticks (30 s)**.
- **Tools & drops:** blocks that don't require a tool keep your hand as-is. If `requires_correct_tool` holds, your held slot is kept when `has_correct_tool_for_drops` passes; otherwise the first harvesting **hotbar** slot `0..=8` (`ItemStack.isCorrectToolForDrops` + live `has_correct_tool_for_drops`) is selected temporarily and restored when the dig ends — **only** if you are still on that slot (your own hotbar input is never overridden). With no harvesting hotbar tool the placer pauses with `NeedsTool` rather than destroying stone/ore drops, and re-checks harvestability again right before breaking.
- **Completion:** `player.destroy_block(host, pos, true)` runs vanilla break hooks, loot, tool wear, exhaustion and mined stats, collecting drops into your inventory (overflow drops at your feet). Neighbour shapes are then re-fitted (`walls` / `fences` / `stairs` change when a neighbour is removed), inventory is re-read fresh (including pristine drops), and placement commits atomically. Walking out of reach, changing the block, switching away from an auto-selected tool, rotating/moving the schematic, toggling auto/replace off, respawning, changing dimension or logging out clears the crack stage (`-1`) and stops cleanly. Re-entrant harvest-hook `None` answers count as zero progress rather than failing spuriously.
- **Creative:** breaks instantly once every **5 ticks** (`creative_break_ready`) after the same safety/veto checks.
- **Spawn-protection note:** `mod_api` `7a34d592` exposes no `under_spawn_protection` read, and `break_canceled` covers break listeners, game-master blocks and Adventure checks but not vanilla's op-level spawn radius or world border (border is checked separately). Servers protecting spawn should cancel `break_block` (which `break_canceled` queries before digging and `destroy_block` re-runs).

### One atomic transaction per placement

For each accepted candidate, `commit_one` opens **one `host.transaction`** that re-reads the target, companion cell, game mode, alive/build state, every chosen inventory slot (`item`, `count >= take`, no damage, pristine projection) and protection inside the journal, then stages:

- `player.place_block(tx_host, level, pos, fitted, face, true)` (vanilla `Block.setPlacedBy` + vetoable `entity_place`),
- `player.set_inventory_slot(tx_host, slot, stack.shrink(take))` for the exact planned decrements (none in Creative),
- the block's own deferred place sound (`LevelRef::play_sound`, when `Auto-place block sounds` is On) and `StatType::Used`.

`Ok` commits block + items + deferred sound/stat together and swings the main arm once; `Aborted`, `CommitRefused`, `Unavailable` or `InvalidContext` rolls the whole block back with **no lost items and no sound**. `Store` is **never** held across world probes, `host.transaction`, chat sends or `holo.sync_player` (`block_changed` locks `Store` during commit).

### Budgets & pause feedback

| Knob / bound | Value |
| --- | --- |
| Per-player default | **OFF** (`interval_override` / `burst_override` default to Options: `2` ticks, `1` block) |
| Work per pass | ≤ **128** ranked nearby cells (primary layer first, then in front of camera, then nearest; fair rotating window after an unproductive pass), ≤ **24** live probes, ≤ **`burst` (`1..=4`)** single-block placements; **one** active dig per player ticks every server tick (O(1) target lookup, ≤ 600 ticks) |
| Quiet pause chat | Each new `(pause, item)` stall episode chats **at most once** — an unchanged pause **never** repeats in chat (v0.3.5 re-sent every 100 ticks / ~5 s); distinct reasons without progress have a **20-tick** anti-flap window and flap-back to an already-notified reason stays HUD-only; real placement/replacement progress or stop → start opens one fresh notice. Colors are calm (**green** layer done, **gray** expected waits / manual-only cells, **yellow** item / tool / setting needed — no alarming red) with fitting buttons: `[Materials]`, `[Next layer]` + `[Layers]`, `[Layers]`, `[Easy: ON]`, or `[Replace: ON]` + `[Fix with auto]`; HUD & action bar carry live state |
| Pause reasons | Wrong dimension, dead, Spectator/Adventure/build permission, out of reach, layer(s) done, nothing placeable nearby, missing item, only special/NBT stacks, entity obstructed, cannot survive, no support face (`No neighbor`), manual-only fluid / block-entity / companion / unresolved cells (`Manual`), world border, spawn/region protection, mod veto, unloaded chunk, safe busy / Creative break-cooldown retry, **Replace wrong off**, **missing harvesting hotbar tool**, **unsafe break refused** |

## Controls & `/schemkeys`

`M` opens the dashboard and `N` opens the materials list on their own, outside the rebindable set, so those two keys always work even if every binding is cleared.

All 14 quick actions appear in **Options > Controls > Litematica** (and as a Key Binds row on the generated mod Config page). Starling saves your choices in `sunrise-mods.txt`; `/schemkeys` lists, rebinds and resets the exact same mappings.

| Action ID | Default key | Equivalent `/schem` / chat action |
| --- | --- | --- |
| `open_panel` | `M` | `/schem` unified touch panel |
| `toggle_holo` | `H` | `/schem holo toggle` (Follow layer → All → Off) |
| `cycle_tint` | Unbound | `/schem holo tint` (Models → Balanced → Full) |
| `cycle_frame` | Unbound | `/schem holo frame` (Off → Layer ring → Box) |
| `toggle_auto` | `J` | `/schem auto` (opt in / stop; respects policy) |
| `place_once` | `V` | `/schem place once` |
| `layer_prev` | `Page Down` | `/schem layer prev` |
| `layer_next` | `Page Up` | `/schem layer next` |
| `layer_at_feet` | Unbound | `/schem layer here` |
| `origin_at_feet` | Unbound | `/schem origin here` |
| `origin_ground` | Unbound | `/schem origin ground` |
| `rotate_90` | Unbound | `/schem rotate` (+90°) |
| `toggle_compact_hud` | Unbound | `/schem hud compact` |
| `toggle_easy` | Unbound | `/schem easy toggle` (row `14`, aliases `easy` / `easy_place`; rows `1..=13` unchanged) |

- Bindings use `KeyConflictContext::InGame`, so typing in chat or an open screen never triggers them.
- Client polling (`client_tick_pre` → `ModKeyMappingRef::consume_click`) spaces sends by ≥2 client ticks and backs off calmly when disconnected or talking to a server without the optional channel. On a vanilla-only server, `/schemkeys` still works locally and chat buttons / `/schem` remain unchanged.
- Each press sends **one closed `ControlAction`** over `.optional()` typed `schem_planner:control` v2 — never a free-form command string. The server enforces `control_allowed` (≥2 server ticks between control packets per player, first press at tick 0 allowed) and runs `commands::run_control` with the same `Prefs` guard, HUD invalidation, save debounce, lock-free holo sync / `wake_auto` / `auto_place::run` ordering as the chat buttons.

## Live settings (Options > Mods > Litematica)

| Setting | Default | Notes |
| --- | --- | --- |
| Enable planner | On | Stops auto-place, disables commands/HUD and clears shown personal sidebars on the next tick |
| Restore placement on join | On | Reloads your saved placement when its file exists in the same dimension (auto-place stays **OFF**) |
| HUD display | Sidebar | `Off`, `Sidebar`, `Action bar`, `Sidebar + action bar` |
| Material rows in sidebar | **4** (1–9) | Top-needed items as plain `have/total` when HUD display is `Sidebar`; total lines always stay within vanilla's 15-line limit |
| Compact phone sidebar | **On** | `Y=…` (`placed/total %`) + one `Need` (`· N sh`) row; `/schem hud compact` overrides per session |
| Count fluids as buckets | On | Rebuilds cached plans live when toggled |
| Default layer mode | All layers | Applied to newly loaded schematics without a saved row |
| Range height | 5 (2–16) | Shown only when Default layer mode is `Layer range` (`show_setting_when_choice`) |
| Skip empty layers | On | Prev/Next jump between non-empty `Y` layers |
| Material sort order | Most left to gather | `/schem sort` overrides per session |
| **Hologram:** Hologram mode | Follow layer | `Follow layer`, `All layers`, `Off`; `/schem holo` overrides per session |
| **Hologram:** Verifier tint mode | **Balanced** | `Models only`, `Balanced`, `Full verifier`; `/schem holo tint` overrides |
| **Hologram:** Placement guide frame | **Layer ring** | `Off`, `Layer ring` (single floor-`Y` ring + 3 axes), `Full box`; `/schem holo frame` overrides |
| **Hologram:** Correctly placed blocks | **Hidden** | `Faint green` (only when tint ≠ `Models`) or `Hidden`; `/schem holo placed` overrides |
| **Hologram:** Ghost model opacity | **60%** (12–90%) | Stays above `translucent_moving_block`'s `<0.10` alpha discard floor; `/schem holo alpha` (12–95) overrides |
| **Hologram:** Verifier face overlay | **35%** (0–80%) | Wrong/extra use full slider alpha; `Full` missing uses `44/76`, `Faint` placed `32/76`; `0` hides face overlays |
| **Hologram:** Hologram radius | 96 blocks (16–192) | Distance to `16³` section boxes; `/schem holo radius` (16–256) overrides; `Extra` air probes cap at 64 |
| **Hologram:** Max ghost copies / frame | 4,096 (256–16,384) | Nearest sections submit first when capped |
| **Hologram:** Max overlay quads / frame | 4,096 (256–32,768) | Nearest sections submit first when capped |
| **Hologram:** Max cached sections | 64 (4–256) | Resident `16³` batches; older resident sections re-check round-robin every 40 ticks once ≥ 200 ticks old |
| **Hologram:** Cull interior full-cube faces | On | Only between two `is_solid_render` non-block-entity ghost cubes; equal-status tint faces are always culled |
| **Hologram:** Highlight extra blocks | On | Checks non-replaceable blocks where regions explicitly want air (not drawn in `Models` tint) |
| **Hologram:** Five verifier colors | `#33B3E6` · `#FF3333` · `#FF9010` · `#FF4CE6` · `#11FF11` | Live RGB pickers for missing / wrong block / wrong state / extra / placed |
| **Auto-place:** Allow Survival auto-place | On (per-player **OFF**) | Master switch for `/schem auto` and `/schem place once`; never enables a player's placer by itself |
| **Auto-place:** Replace wrong blocks | **On** | Replaces red wrong blocks / orange wrong states with plain carried items (empty hand OK) via fair Survival digging + hotbar harvest tool / drops, or Creative's 5-tick break delay; block entities & unbreakable blocks are never broken; `/schem auto replace` overrides per session |
| **Auto-place:** Interval | 2 ticks (1–20) | Server ticks between passes; `/schem auto interval` overrides per session |
| **Auto-place:** Max blocks per pass | 1 (1–4) | Each block commits in its own independent transaction; `/schem auto burst` overrides |
| **Auto-place:** Reach | 4.5 blocks (2.0–5.0) | Checked against both target and clicked support AABBs plus target-centre cap |
| **Auto-place:** Block sounds | On | Deferred inside the transaction so aborted placements never play a sound (shared by Easy Place) |
| **Auto-place:** Allow Easy Place (one-click placement) | On (per-session **ON**) | Master switch for `/schem easy`, `[Easy: …]` and `toggle_easy`; turning it Off clears per-session overrides so re-enabling follows Settings |
| **Auto-place:** Easy Place enabled by default | **On** (since v0.3.6) | Default for sessions following Settings (`/schem easy default`); `/schem easy off` opts out per session; switch Off here for classic opt-in behavior |
| **Auto-place:** Easy Place: hold Place to keep building | **On** | Matching Litematica `easyPlaceHoldEnabled`: holding Use / touch Place keeps placing at vanilla's repeat delay; Off places once per press; `/schem easy hold` overrides per session |

## Performance & safety budgets

| Concern | Bound |
| --- | --- |
| File I/O in ticks | **None.** Reads happen only on `list` / `load` / join restore; state writes are debounced (40 ticks after edits) or immediate on load/unload/logout/stopping, via `.tmp` + rename |
| Directory / state / export limits | Non-recursive, regular files only (no symlinks), ≤ 2,000 listed files; ≤ 16 MiB input / 64 MiB inflated; state ≤ 1 MiB / 4,096 rows |
| Plan & cost rebuilds | Only on load, origin/rotation/mirror change, or fluid-setting change (`Placement::revision`-keyed); each distinct palette state maps once into `targets` + `place_costs` |
| Layer world reads | One pass over non-air schematic cells at the tracked `Y`, capped at **8,192** `level.block_state` reads; larger layers switch to incremental live-delta mode instead of blocking a tick |
| Block changes | AABB + dimension check first, then O(1) bucket update from `event.old` / `event.new` with **zero** world reads |
| HUD network sends | At most every 10 ticks per player, skipped when unchanged (action bar keepalive 40 ticks; sidebar keepalive 100 ticks); carried items re-read at most every 20 ticks while HUD is visible |
| Client hologram extraction / render | ≤ **4 sections / 4,096 world reads / 512 detailed checks** per client tick (first dirty section up to 8,192 / 4,096), **dirty sections scheduled first**; ≤ 150,000 indexed cells; stale-while-revalidate draw of matching-key sections; ≤ 128 local echo-tracking entries (30 ticks); **zero** world/file/registry reads in `submit`; `Store` dropped before every `ToClient::send` |
| Auto-place pass | Scheduled lock-free in `server_tick`; ≤ 128 candidate cells, ≤ 24 world probes, ≤ `1..=4` placements every `1..=20` ticks; one active dig advances 1 `destroy_progress` read/tick (≤ 600 ticks, integer-millionth accumulator); `Store` dropped before probes, harvest queries, breaks, transactions, crack/slot cleanup and chat |
| Control packets | Closed enum only; client send spacing ≥ 2 ticks; server `CONTROL_MIN_INTERVAL = 2` ticks per player |
| Easy Place | Client voxel walk ≤ **24 steps** / ≤ `min(6.0, reach + 0.5)` blocks stopped at crosshair block; client lock released before `send`; client + server pacing ≥ 2 ticks; **1** candidate / **1** transaction per accepted click; action-bar refusals throttled 40 ticks; `Store` dropped before all world reads, `commit_one` and action-bar sends |
| Unloaded chunks / other dimension | `block_state` returning `None` counts as `Unknown` / `Unloaded`, never loads chunks; HUD shows the placement's dimension when you are elsewhere |

## Troubleshooting

- **`File '…' was not found`:** run `/schem folder`, copy the file into that exact `config/schematics/` directory (not `Downloads/`), then `/schem list`.
- **`Unresolved block states: …`:** the schematic uses blocks from a mod not installed on your Starling instance, or a block ID that changed across versions. Install the content mod or substitute those blocks manually; `/schem materials` lists the top unresolved states.
- **Older `DataVersion` / property mismatch:** exact `BlockState` handle matching is used first; if an old property string no longer parses on `26.3`, matching falls back to the resolved block so renamed properties do not stall progress.
- **Large layer shows `Large layer: live delta`:** the layer has more than 8,192 non-air cells; the mod refuses to stall the server tick and counts newly placed blocks incrementally from block changes.
- **Hologram not visible:** open `/schem` and check `[Holo: …]` is not `Off`, you are in the placement's dimension, and you are within `Radius` blocks of the schematic. On a remote server run `/schemholo`: `Channel: no` means the client or server rejected the optional channel; a `Client load issue` line names the client folder or file mismatch.
- **Too much blue / want pure block colours:** v0.3.1 defaults to `[Tint: Balanced]` (no cyan missing wash) and `[Placed: Hidden]`. Tap `[Tint: …]` once for `Full` (classic cyan missing shells) or again for `Models` (no face tint at all), and `[Frame: …]` cycles `Layer ring` → `Full box` → `Off`.
- **Hologram blinks or looks stale after placing:** update to **v0.3.2**, tap **Compile**, and fully restart Starling. v0.3.2 removes the post-placement full-cache wipe, rebuilds dirty sections first, draws cached batches until the atomic swap, and flushes ≤ 8-position edits on the next tick (also in singleplayer / LAN host worlds). `/schem holo refresh` or `/schemholo reload` forces a clean re-read if an older session cached stale state.
- **Touch key `M` overlaps the sidebar title:** keep **Compact phone sidebar** On (default; `/schem hud compact on`): v0.3.2 caps compact file names at 12 chars, material labels at 13 chars and uses a short `+N more` row so the narrower box keeps its centered title left of Starling's top-right touch key. You can also drag mod touch buttons in Starling's touch-control layout or unbind `open_panel` in Controls / `/schemkeys`.
- **Auto-place paused:** since v0.3.6 each stall chats **once** (no 5-second repeat loop) while the `Auto` HUD row / action bar keeps showing live state (`Mine N%` while digging): `Move closer` / `too far` → walk closer or tap `[At feet]`; `need <item>` / `only renamed / NBT stacks` → bring plain unrenamed stacks into hotbar/offhand/main (`[Materials]`); `Needs support` / `No neighbor` (`floating ghost`) / `In the way` → place a support block or step aside; `Manual` (`place manually (water, chest, sign or special part)`) → fluids, block entities (chests, furnaces, signs) and upper door/bed halves are skipped for safety — place them yourself, or tap `[Easy: ON]` for aimed solid ghosts; `Protected` / `vetoed` / `outside world border` → move inside bounds or ask the region owner (vetoes roll back with zero item loss); `Wrong block` → `[Replace: ON]` + `[Fix with auto]` (or `/schem auto replace on`); `Need tool` → put a pickaxe/axe/shovel that harvests the block into hotbar `0..8`; `Can't break` → bedrock/barrier, block entity, held debug stick or zero dig progress (break it manually). Moving/rotating/mirroring the schematic intentionally stops auto-place; re-enable with `/schem auto on` after aligning.
- **Easy Place click does nothing / places normally:** Easy Place starts **On** in v0.3.6 — if you opted out, run `/schem easy on`; then check `/schem easy` shows **On** (policy allows it), `[Holo: …]` is not `Off`, the file matches on your device (`/schemholo`), you aim at a **missing** cell within reach in the active layer, and on multiplayer the server runs `schem_planner` ≥ v0.3.3 so `schem_planner:easy` is negotiated. An action-bar `Easy Place: …` line names a server refusal (`need <item> in your inventory`, `too far - walk closer`, `wrong block here - break it or use /schem auto on`, `needs a supporting block or open space`, `an entity is in the way`, `protected`, `vetoed`, …). Upgrade + **Compile** + restart when moving from ≤ v0.3.2 (holo v3 / control v2 / easy v1).
- **Key does not fire:** run `/schemkeys list` (`Unbound` means no key assigned), close any open screen, and check for a conflicting binding in **Options > Controls > Litematica**. Server actions are rate-limited to one per 2 ticks.
- **Low FPS on a huge schematic:** switch `/schem holo layer` (or `Single` layer mode), `[Tint: Models]` or `Balanced`, `[Frame: Layer ring]`, reduce `Hologram radius` to `48–64`, `Max ghost copies` to `1,024–2,048` and `Max cached sections` to `16–32`; `/schemholo` shows whether the per-frame cap was hit.
- **Personal sidebar missing:** another world scoreboard packet can reclaim the ordinary sidebar slot; run `/schem hud` or `/schem` to re-send your personal sidebar.
- **Compile error after upgrading:** tap **Close** (not **Restart now**), re-import the latest `schem_planner.smod`, tap **Compile**, and restart Starling after a successful build.

## Architecture & development

`rust/schem-core` is the single source of truth (`0.2.0`, unchanged in v0.3.6). Starling's native builder refuses path dependencies that escape the `.smod`, so [`tools/sync_schem_core.py`](../../tools/sync_schem_core.py) copies the core sources, `LICENSE` and `NOTICE` into `src/schem_core/` and generates a concrete, `[workspace]`-free, **dependency-free** `src/schem_core/Cargo.toml` (`default = []`, `flate2-backend = []`).

- Desktop `schem-core` defaults to `flate2-backend` (`flate2` with `rust_backend`); the `.smod` build disables default features and decodes RFC 1950 / 1951 / 1952 through `schem_core::inflate` (safe Rust, `#![forbid(unsafe_code)]`).
- `schem_core::plan` owns game-independent placement plans, stack/shulker math, gather summaries, `schem.plan.v1` exporters and bounded TSV state encoding.
- `src/session.rs` bridges live `mod_api` registries, per-palette `targets` + `place_costs`, inventory reads, layer progress, scope-explicit compact/full HUD (`update_hud`, ≤ 15 lines) and non-draining `HoloSync` v3 snapshots (`commit_holo_sent` clears edit queues only when `refresh` still matches).
- `src/holo_core.rs` is game-independent: layer/display/`TintMode`/`FrameMode` parsing, verifier fact classification, `draws_status_overlay` / `status_overlay_argb` / `tint_shell_faces`, `SectionPlan` region-order indexing, `TickBudget` / `DrawBudget`, single-floor `layer_edges`, FNV-1a, `SectionPlan::slot_at`, and the validated `Wire` `HoloSync` v3 schema.
- `src/holo.rs` owns `HoloHub` (frozen `ToClient<HoloSync>` token + `Arc<Mutex<ClientHolo>>`, next-tick fast flush for ≤ 8 dirty positions), two-pass client section extraction (`vis_by_pos` status culling), dirty-first budgeted rebuilds with `local_pending` / `local_rebuilt` echo suppression, stale-while-revalidate render submission, `guide_lines` by `FrameMode`, `/schemholo` diagnostics and the hologram tab of `info_summary`.
- `src/auto_core.rs` is host-free auto-place & ground policy: `PlaceCost`, `PlacePause` (24 reasons incl. `WrongOff` / `NeedsTool` / `UnsafeBreak` / `WrongPresent`), non-persisted `AutoState` (once-per-stall notice + 20-tick `PAUSE_FLAP_MIN_INTERVAL`, `replaced_total`, `last_break_tick`), `MineTarget` / `MineStep` / `advance_progress` (integer millionths, 600-tick cap), `crack_stage`, `breaker_id`, `effective_break_reach` / `within_break_reach`, `choose_tool_slot`, `creative_break_ready`, AABB + centre-cap reach, border test, deterministic `CellRank`, hotbar→offhand→main pristine `plan_consumption`, `face_from_offset`, fair `rotating_window`, and `pick_ground_y` / `ground_origin_y` in `i64`.
- `src/auto_place.rs` is the **only** world/inventory writer: lock-free `run` (`build_snapshot` under `Store` → `execute` probes/digs unlocked → post-commit `AutoState` + targeted `mark_holo_pos`), bottom-up `active_layers`, O(1) `candidate_for` active-dig fast path, `start_replacement` → `advance_mine` → `break_and_place` → `place_cleared`, `clear_mining_host` (crack `-1` + conditional hotbar restore), companion-cell guards, `pristine` stack filter, `#[non_exhaustive]`-safe `map_refusal`, and one scoped `commit_one` `host.transaction` per placement.
- `src/easy_core.rs` is host-free Easy Place policy: closed `Wire` `EasyPlaceRequest { pos, face, load_id }`, coordinate/face validation, `support_face_for`, vanilla `look_direction`, slab `ray_box_enter`, server `aim_consistent`, bounded Amanatides–Woo `trace_ray` (≤ 24 steps), 2-tick `request_allowed` pacing and non-persisted `EasyState` (default ON via `Prefs`, per-session `enabled_override` / `hold_override`, 40-tick `notice_due` throttle).
- `src/easy_place.rs` owns `EasyPlaceHub`: `.optional()` typed `schem_planner:easy` v1, client `interaction_key_mapping_triggered` (Use + main hand) with lock-free-before-send `pick_request` over `HoloSync` v3 + `SectionPlan::slot_at` + `classify_with`, accept-only `Flow::Cancel`, and server `handle_request` (gate under `Store` → unlocked reach/aim/live-`Missing` checks → `place_missing_candidate` → targeted `mark_holo_pos` / throttled action-bar `refuse`).
- `src/auto_place.rs` also exposes the shared single-cell `place_missing_candidate` / `MissingCtx` / `candidate_for` pipeline used by both `execute` (auto-place) and `easy_place`.
- `src/controls.rs` owns `ControlsHub`: 14 `KeyRegistration`s (rows `1..=13` stable, `14` = `toggle_easy`), client `consume_click` polling with backoff, `.optional()` typed `schem_planner:control` v2 (`ControlAction`), and `/schemkeys list | bind | reset`.
- `src/commands.rs` owns `/schem` handlers plus the full `/litematica` mirror (`alias_usage`), feet/`~±N` layer resolution, `ground_surface_y` / `apply_ground_origin`, `unified_panel_lines`, `loaded_quick_lines`, auto/`easy`/`easy hold`/place-once commands, and rate-limited `run_control`; `src/text.rs` centralizes EN/AR `Text` builders with English fallbacks across **473** paired `en_us` / `ar_sa` keys.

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

With stable Rust + Clippy on a PC (Linux/macOS), run the same host preflight Mods CI runs — it stages a temporary copy against the pinned Starling source tree (no NDK or game assets needed) and runs `cargo check`, `cargo test` and `cargo clippy -D warnings`:

```bash
python3 tools/native_sdk_check.py run --mod schem_planner
```

See [Engine notes](../../docs/ENGINE_NOTES.md#how-compile-v2-stages-a-native-mod), [Schematic toolkit documentation](../../docs/SCHEMATICS.md) and [Adding a mod](../../docs/ADD_MOD.md).

**Attribution:** `src/holo.rs`, `src/holo_core.rs`, `src/auto_core.rs`, `src/auto_place.rs`, `src/easy_core.rs`, `src/easy_place.rs` and `src/controls.rs` are original Starling `mod_api` code (MIT). Verifier colours, alpha conventions and property semantics match Litematica's documented behavior via `schem_core::verify` without copying any Litematica Fabric renderer/printer code, mixins or assets; Litematica is an official mod by **masa (maruohon)** and **Sakura-Ryoko**, with printer design credit to **aleksilassila** (see [NOTICE](NOTICE)).

**0.6.2:** The picker and placement controls keep the server command path for singleplayer/LAN hosts and compatible servers. Unsupported servers still offer a read-only preview.

## Starling v0.9.3 and multiplayer commands

The [v0.9.3 source package](../../dist/starling-0.9.3/schem_planner.smod) targets the released `e8f7d15` build. Import it and run **Options > Mods > Compile**. Packaging and pin verified; native compilation and Android gameplay are not verified for this variant.

On a server without the mod, run `/schemlocal` to list the phone's files and open a read-only hologram. `/schem load` and `/litematica load` are server commands. Easy Place and Auto Place require the mod on the server too.

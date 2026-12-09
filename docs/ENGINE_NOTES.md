# Starling / Sunrise Engine Notes

Practical notes verified against `starling-client/starling` tag **`v0.9.1`** (`8eb271b31629aa7941618596b70ca93fc576fcb5`, Minecraft: Java Edition **`26.3`**). Re-check these against upstream when `starling.json` moves to a newer Starling tag. The Previews of 28 Nov onward and v0.9.1 are all Sunrise, so a pin move between them changes the SDK the mods build against, not the package format.

## Version & package matrix

| Channel | Engine | Package | PC tool | On-device build |
| --- | --- | --- | --- | --- |
| **Starling Preview 8+ and v0.9.1** | Sunrise (Horizon fork) — MC Java **26.3** | `.smod` (`sunrise-mod.toml`, derived `api = "0.2"`) | `cargo sunrise-mod` (Rust 1.95+) | Content: none · Native: **Compile v2** → `lib<id>.so` (Android ARM64) |
| **Starling 0.9.0 (stable)** | Horizon + Horizon mod loader | `.hmod` / prebuilt `.smod` | Horizon toolchain | Different pipeline — **not** the target of this repository |

### Import flow (`sunrise-client/src/import.rs`, `AndroidManifest.xml`)

- Starling Preview registers `*.smod`, `*.hnmod`, and `*.starling` intent filters so Downloads / file managers can hand packages directly to the app.
- A `.smod` with `[native]` imports as `Kind::NativeMod` into `sunrise-native-mods/<id>.hnmod` and prompts the player to compile it in **Options > Mods**.
- A content `.smod` imports into `sunrise-mods/` and is enabled in **Options > Mods** or during world creation (**More > Mods & Data Packs**).

## How Compile v2 stages a native mod

Sources: `sunrise-client-gameplay/src/game/starling/native_builds.rs` and `tools/android_native_sdk.py`.

1. Enabled native bundles are read through `sunrise_mod_package::index::native::Bundle::read`.
2. Starling checks the build store (`starling-client/mod-builds`) for a `lib<id>.so` matching the **exact APK commit + package digest + target ABI**; on a miss it requests a build from the build service (with **Use GitHub (slower)** as fallback).
3. For plain `mod_api::Hooks` mods (no `[native.mixin/module/bridge/loop]` tables), `stage_package`:
   - unpacks into `native-mods-build/<id>/` and validates `id` against `[a-z0-9][a-z0-9_]{0,63}` plus `[native]`;
   - rewrites `Cargo.toml` to `smod-<id>` (`crate-type = ["dylib"]`) and points `sunrise-mod-api` at that build's own `crates/sunrise-mod-api`;
   - detects `#[mod_api::sunrise_mod]` in root `src/lib.rs` → `crate::hooks`;
   - rewrites `#![forbid(unsafe_code)]` to `#![deny(unsafe_code)]` and appends `mod starling_native_entry;`;
   - hashes every sorted file name, its `u64` little-endian length, and its bytes into `package_digest`.
4. The phone downloads `lib<id>.so` and extracts the full bundle under `native-libs/sunrise-native-mods/<id>/` (which is how bundled `assets/<id>/lang/*.json` reach the settings UI), then loads the library on **game restart**.
5. Because `package_digest` covers **all** packed files (including a bundled `README.md`), any byte change produces a fresh library; any Starling APK update changes the commit pin and requires **Compile** again.

### Host preflight against the pinned `mod_api` (`tools/native_sdk_check.py`)

Packaging checks alone never type-check `mods/*/src/*.rs`. Before v0.2.1, an invalid root import (`mod_api::{TextClick, TextStyle}`) survived every Python gate and failed only inside on-device Compile v2 (`E0432`).

`cargo sunrise-mod check` normally downloads `sdk-<full-sha>` from `sunrise_addresses::SDK_RELEASES` (`sunrise-org/sunrise`). Our pin `8eb271b31629aa7941618596b70ca93fc576fcb5` is the `starling-client/starling` v0.9.1 commit and has **no** published `sdk-<sha>` release on either repository, so CI fetches the source tarball directly:

1. `plan` / `discover_native_mods` verifies every `[native]` mod against `starling.json` (`sunrise` + `game`), refuses `[native.mixin/module/bridge/loop]` mods on this host-only path, and requires `sunrise-mod-api` to keep the exact sentinel `path = ".sunrise/sdk/api/crates/sunrise-mod-api"` (inline, sub-table, renamed `package =`, or `target.*` form) plus in-package local path deps only.
2. `run` downloads `target.upstream` at `target.commit` (or accepts `--starling-src`), extracting without traversal, hardlinks, devices or size bombs; in-tree doc symlinks such as `CLAUDE.md -> AGENTS.md` are materialized as ordinary file copies.
3. `stage` copies only build inputs (`Cargo.toml`, optional `Cargo.lock` / `build.rs`, `src/`, local path-dep dirs; never `target/`, `.sunrise/`, `__pycache__/`, or symlinks) into a scratch directory and rewrites **only** the sentinel path in that staged `Cargo.toml` to `<starling>/crates/sunrise-mod-api`, re-verifying every dependency table with `tomllib`. `mods/<id>/` is never modified. In place, `sunrise-mod-api` inherits Starling's workspace dependencies/lints and runs `sunrise-mod-api-gen` via its `build.rs` (9 local crates + 23 pure-Rust registry crates; no NDK, ALSA/udev, or Minecraft assets).
4. `run` executes `cargo check --all-targets`, `cargo test --all-targets`, then `cargo clippy --all-targets -- -D warnings -A clippy::question_mark` per mod against one shared `CARGO_TARGET_DIR`, rewrites staged `--> src/...` locations back to `mods/<id>/src/...`, and publishes up to 12 unique full-frame file-linked diagnostics per mod (deduplicating `lib` / `lib test` repeats by error code + primary location, with an overflow notice listing every remaining `path:line:col: message`) through `tools/ci_annotate.py` plus the job summary. Only the purely stylistic `clippy::question_mark` lint (widened in Clippy 1.100 to `let … else { return None; }`) is allowed so frozen, phone-verified mods such as `infinite_trades` v0.1.0 stay byte-identical across stable-Clippy updates; correctness, suspicious, complexity and perf lints remain denied.

Pinned `8eb271b` surface details worth keeping in mind:

- `mod_api` root re-exports `Text`, `TextHover`, `TextFormError`, `InlineImageReplacement`; `TextClick` and `TextStyle` live under **`mod_api::text::`**. `TextStyle` is `#[non_exhaustive]`: cross-crate `TextStyle { …, ..TextStyle::default() }` literals fail `E0639` — mutate public fields on an owned `Text` (`text.style.color = …`, `text.style.click = …`) as Starling's own native tests do.
- Calling `block_states()` on `&dyn Host` requires the extension trait **`mod_api::HostBlockStates`** in scope (`LevelHost` provides it directly). Domain handles (`BlockKey`, `ItemKey`, `PlayerRef`, `LevelRef`, `BlockChangedEvent`, lifecycle events, …) are root-exported via `exports/domains.rs` (`types::*` globs) and generated hooks.
- Copy-only generated events such as `BlockChangedEvent` have **no** lifetime parameter (`&mut BlockChangedEvent`); events carrying borrowed fields (`RegisterCommandsEvent<'_>`, `PlayerLoggedInEvent<'_>`, `ServerTickEvent<'_>`, `SettingChangedEvent<'_>`) do. Eliding `<'_>` on `&mut …Event` is valid in both cases.
- `BlockChangedEvent.dimension` is `LevelDimension` (`sunrise_core::dimension::Dimension`), not `&str`: use `ev.dimension.key().id()` to get canonical `"minecraft:overworld"`-style text.
- `#[host_area]` traits whose first argument is a handle generate **handle** methods, not `Host` methods: `player_world`'s `player_dimension` / `player_level` become **`player.dimension(host) -> Option<Identifier>`** (`.as_str()`) and **`player.level(host) -> Option<LevelRef>`**. Resolve the submitting player with `cmd.player()` (filtering `cmd.entity`) rather than assuming every command source is a player.
- `Store::mark_saved(&mut self)` reads `self.sessions` and writes `self.saved`; never hold a `store.sessions.get(_mut)` borrow across it. Likewise a helper taking `host: &mut dyn ServerHost` plus an `edit` closure must pass a scoped `&dyn Host` reborrow into the closure (`FnOnce(&mut Session, &dyn Host)`) rather than letting the closure capture outer `host` (`E0502`).

## Package rules enforced by `tools/smod.py`

Derived from `docs/modding/src/reference/manifest.md`, `crates/sunrise-mod-package`, and `cargo-sunrise-mod`:

- ZIP paths use `/`, are relative, and contain no `\`, `:`, empty segments, `.`/`..`, trailing spaces/dots, symlinks, executable bits, or case-colliding names.
- Prebuilt executables/objects (`#!` shebang, ELF, `MZ`, `ar`, Mach-O, wasm) are refused — native packages ship **source**, never binaries.
- `id`: `[a-z0-9_]{1,64}` matching `mods/<id>`; `version`: full SemVer `MAJOR.MINOR.PATCH`; `side`: `client` | `server` | `both`.
- `[native]` requires `game` and a 40-hex `sunrise` commit (`mixins`, if present, is also 40-hex). `--strict-pin` fails if `[native] sunrise` differs from `starling.json`.
- Root allowlist: `sunrise-mod.toml`, `icon.png`, `Cargo.toml`, `Cargo.lock`, `uses.json`, `README*`, `LICENSE*`/`LICENCE*`/`COPYING*`/`NOTICE*`, plus `src/`, `assets/`, `data/`, `runtime/`. Dotfiles, `target/`, `__pycache__/`, and `mod.json` stay out of the archive.
- `completed_manifest` injects `api = "0.2"` and `capabilities = ["registries"]` before the first table header when omitted, mirroring `cargo sunrise-mod build`.
- `icon.png`: square PNG, nonzero side ≤ `512` px, ≤ `256 KiB` (workshop icons are `128×128`, typically `< 2 KiB`).
- `[runtime]` entries must point to `runtime/...` files and match their **SHA-512** digest.
- Deterministic packing: sorted entry names, fixed timestamp `(2026, 12, 5, 0, 0, 0)`, Unix mode `0o100644`, Deflate level 9, then re-opened and verified.

## Content & localization checks

- Every `.json` under `assets/` and `data/` is parsed; resource paths must match `<root>/<namespace>/<path>` with `[a-z0-9_.-]` segments.
- Own-namespace reference checks cover:
  - `blockstates` variants → `models/...`;
  - model `parent` and `textures.*` → `models/...` / `textures/...`;
  - item definitions `model.model` → `models/...`;
  - shaped/shapeless recipe results & ingredients → declared items;
  - `minecraft:item` loot entries → declared items;
  - `tags/block` / `tags/item` literal values → declared blocks/items.
- `data/<ns>/sunrise/block/*.json` declarations require a string `template` and implicitly create a matching item unless `"item": false`.
- With `require_bilingual: true`, `assets/<id>/lang/en_us.json` and `ar_sa.json` must both exist, contain non-empty strings, have identical key sets, and provide names for declared blocks/items.
- Literal `SettingSpec::*(..., "<key>", ...)` labels and `.tooltip("<key>")` calls in `src/lib.rs` starting with `<id>.` must exist in `en_us.json`.

## Reusable native pattern

`mods/infinite_trades` is the reference implementation for event-driven gameplay tweaks:

- `OnceLock<SettingKey>` fields populated in `register`, read through generic helpers (`<H: Host + ?Sized>`) with `unwrap_or(default)` fallbacks.
- Mutate writable event snapshots in post-action hooks (`trade_with_villager`) when the game applies changes before the next loop iteration.
- Use `HostSide::Server` + `Hand::Main` filtering in `entity_interact` to repair persisted state, then return `None` to continue vanilla behavior.
- Keep rules pure (`Stock`, `Rules`, `tune_after_trade`) and unit-test them without host handles or `mod_api::__private`.

## Upstream references

- Creator docs: `docs/creators/mods.md`, `docs/creators/api-changes.md`
- Modding book index: `docs/modding/src/SUMMARY.md`
- Hooks & hosts: `docs/modding/src/start/writing-hooks.md`, `docs/modding/src/concepts/hooks-and-the-host.md`
- Parts, attachments, transactions: `docs/modding/src/concepts/`
- Settings: `docs/modding/src/how-to/mod-settings.md`
- Manifest & packages: `docs/modding/src/reference/manifest.md`
- Native mods on Starling: `docs/starling-native-mods.md`
- Publishing to `playsunrise.net/mods`: `docs/modding/src/how-to/publish.md`

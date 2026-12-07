# Starling / Sunrise Engine Notes

Practical notes verified against `starling-client/starling` tag **`preview-2026.12.05`** (`7a34d592d5da792abe8a003eaab564f2711a83fb`, Minecraft: Java Edition **`26.3`**). Re-check these against upstream when `starling.json` moves to a newer Preview tag.

## Version & package matrix

| Channel | Engine | Package | PC tool | On-device build |
| --- | --- | --- | --- | --- |
| **Starling Preview 8+** | Sunrise (Horizon fork) — MC Java **26.3** | `.smod` (`sunrise-mod.toml`, derived `api = "0.2"`) | `cargo sunrise-mod` (Rust 1.95+) | Content: none · Native: **Compile v2** → `lib<id>.so` (Android ARM64) |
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

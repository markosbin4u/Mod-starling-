# Changelog

Notable releases and workshop changes are recorded here, loosely following [Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and [Semantic Versioning](https://semver.org/). Each mod's authoritative version lives in `mods/<id>/sunrise-mod.toml`; package digests live in [`dist/mods.json`](dist/mods.json).

## [Unreleased]

### Added
- **Schematic toolkit — Stage 1:** standalone [`rust/schem-core`](rust/schem-core/README.md) library (`std` + pure-Rust `flate2`, `#![forbid(unsafe_code)]`, edition 2024) and [`rust/schem-cli`](rust/README.md) adapted from the MIT-licensed Horizonmatica / Horizon Litematica port (`keksi2k` &amp; contributors), with upstream `LICENSE` + `NOTICE` preserved and the auto-build `printer` planner intentionally omitted.
- Stdlib-only [`tools/schem.py`](tools/schem.py): NBT reader/writer (gzip, zlib, raw; preserved integer widths; modified-UTF-8 decode), straddling LSB-first `BitArray` pack/unpack, `.litematic` v1–v7 (negative region sizes), Sponge `.schem` v1–v3 varints, structure `.nbt` (`structure_void` defaults), MCEdit `.schematic` reader with neighbor/TileEntity fixups, and verified `.litematic` v7 conversion (`roundtrip`).
- Canonical **`schem.report.v1`** JSON (byte-identical between Rust and Python), Markdown, and TSV reports: blocks → stacks → shulker boxes (`27×64`) → double chests (`54×64`), special state multipliers (double slabs, snow layers, candles, pickles, petals, multiface faces; zero-count upper door halves / bed heads), crop→seed &amp; fluid→bucket mapping (`--no-fluids`), and per-`Y` layer breakdown (`--no-layers`).
- Deterministic cross-language fixtures (`schem.py make-fixtures`), [`tools/test_schem.py`](tools/test_schem.py) (27 tests incl. an independent big-int bitstream oracle and full 64,155-cell roundtrip), [`tools/ci_annotate.py`](tools/ci_annotate.py) for API-visible CI diagnostics, and aggregate-only golden expectations for the user-supplied `mansin-medieval-ub7ndx24.litematic` sample (`ImBlueMoonMc`; **10,475** non-air blocks, exact `TotalBlocks` match; sample file not redistributed).
- **Schematics CI** workflow: Python suite, `cargo test --workspace --all-targets` (48 tests), `clippy -D warnings`, byte-for-byte Rust/Python parity across 6 fixtures × 3 option sets, optional mounted-sample `cmp`, and example report artifacts; updated `docs/SCHEMATICS.md`, `docs/ROADMAP.md`, and README. GitHub Actions bumped to `checkout` / `setup-python` / `upload-artifact` `@v7`.

### Fixed
- **Upstream MCEdit legacy-table bug:** rows after `0` in `legacy_blocks::TABLE` carried four leading spaces inside the raw string, which Rust's `u32::parse` rejected so all 1,694 non-air rows were silently skipped (e.g. `1:1` granite decoded as air) when built only as a mixin. Dedent + defensive `trim()`, a 1,695-row integrity test, and byte-synced `tools/data/legacy_blocks.tsv` now keep every entry reachable in both engines.
- Rust NBT reader now accepts RFC 1950 **zlib**-wrapped NBT in addition to gzip and raw NBT, matching `schem.py`, with a cross-wrapper equivalence test.

## [0.1.0+workshop.2] - 2026-12-07

### Changed
- Switched all public repository documentation, catalogs, mod pages, issue forms, and PR guidance to English while keeping `en_us` + `ar_sa` in-game localization.
- Refreshed the README banner and added a 1200×630 social preview card (`docs/assets/social-preview.png`).
- `MODS.md` now renders per-mod highlights from `features_en` in `mod.json` alongside a summary table and package verification details.
- Pointed `download_branch`, catalog raw URLs, the `infinite_trades` download button, and the default-branch CI badge at `main`; added test guards against feature-branch download URLs.
- Aligned `infinite_trades` manifest authors and `LICENSE` copyright with `markosbin4u`.

## [0.1.0+workshop.1] - 2026-12-07

### Added
- Multi-mod layout under `mods/<id>/` and pinned target configuration in `starling.json` (Starling Preview 8, `preview-2026.12.05`, MC `26.3`, Sunrise `7a34d592d5da792abe8a003eaab564f2711a83fb`).
- Stdlib-only `tools/smod.py` CLI: `new` (native / content scaffolds), `list`, `check`, `build`, `icon` (6 monogram themes + custom pixel sprites), `pin`, and `catalog` (`--check`).
- Deterministic packaging into `dist/<id>.smod`, orphan package pruning on `build --all`, source-to-package freshness checks, generated `MODS.md`, README catalog block, and `dist/mods.json`.
- Isolated `tools/test_tooling.py` suite and **Mods CI** GitHub Actions workflow publishing `.smod` artifacts.
- Compatibility wrappers for `build_smod.py` and `tools/make_icon.py`.
- Developer guides (`docs/ADD_MOD.md`, `docs/ENGINE_NOTES.md`), roadmap, contributing guide, issue forms, and PR template.

## [infinite_trades 0.1.0] - 2026-12-06

### Added
- Initial release of **Infinite Villager Trades** (`infinite_trades` v0.1.0) for **Starling Preview 8** (Minecraft Java `26.3`, Android ARM64).
- Resets `uses` after every completed take (including multi-take clicks) and repairs `max_uses < 1` so offers never show out-of-stock.
- Zeroes `demand` to prevent repeat-trade price hikes while preserving Hero of the Village / zombie-curing discounts (`special_price_diff`), base prices, and XP.
- Restocks previously locked offers on main-hand server-side interaction before the trading UI opens.
- Optional Wandering Trader support, four live toggles localized in English and Arabic, pure-logic Rust unit tests, and a 128×128 pixel-art emerald infinity icon.
- Verified on-device via Starling **Compile v2** and in-game trading.

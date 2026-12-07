# `schem-core`

Game-independent Rust schematic engine for **Starling Mods** (`v0.2.0`), with **no game/engine dependencies** and `#![forbid(unsafe_code)]`. Default builds use `std` + pure-Rust `flate2` (`rust_backend`); `--no-default-features` is **100% `std`-only** and decodes gzip / RFC 1950 zlib / raw NBT via the built-in `inflate` module.

- **Formats:** Litematica `.litematic` v1–v7 (including SubVersion 1 LSB-first bit entries that straddle `u64` boundaries and negative region `Size`), Sponge `.schem` v1–v3 (LEB128 varints, v3 `Blocks.Palette`/`Blocks.Data`), vanilla structure `.nbt` (`palette` or first `palettes`, unlisted cells = `structure_void`), and legacy MCEdit `.schematic` (1.12 ID/data table).
- **Geometry &amp; placement:** checked region extents, area boxes without `i32` overflow, `Placement` with property-aware `Rotation` / `Mirror` (overlap-exact multi-region `wanted_ref` via union-find) and `LayerMode` (`All`, `Single`, `Above`, `Below`, `Range`).
- **Materials &amp; verification:** `items_for_state` (double slabs, snow layers, candles, pickles, petals, multiface veins; upper door halves &amp; bed heads don't double-count), `planted_by` crop→seed/item mapping, fluid→bucket mapping, and `verify::classify` / `Tally`.
- **Reports:** `report::analyze_bytes` (`flate2`) and `report::analyze_bytes_pure` (`inflate`) emit canonical `schem.report.v1` JSON that is **byte-for-byte identical** to each other and to `tools/schem.py`, plus Markdown.
- **Build plans (`plan`):** `PlacementPlan` with `MaterialSort` (`ToGather`, `Total`, `Name`), `gather` / `compact_stacks` (live max-stack-size aware stacks, 27-slot shulkers, 54-slot double chests), layer windowing &amp; non-empty stepping, `export_json` (**`schem.plan.v1`**), `export_markdown`, `export_tsv`, argument quoting, and `SavedPlacement` `schem_planner.state.v1` TSV encode/decode for the in-game [`schem_planner`](../../mods/schem_planner/README.md) mod.
- **Pure-Rust decompression (`inflate`):** RFC 1950 (zlib) / RFC 1951 (DEFLATE stored, fixed &amp; dynamic Huffman) / RFC 1952 (gzip) with Adler-32 / CRC-32 / ISIZE verification, output caps, and deterministic error vectors; tested under both feature sets in CI.

## Deliberate scope choice

The auto-build **`printer` planner is omitted** from this crate. Parsing, material lists, layer guides, and verification help builders without auto-placing blocks or risking server anti-cheat / community `#mods` rule issues.

## Attribution

Adapted from the game-independent `core.rs` of the MIT-licensed Litematica Horizon port / [Horizonmatica](https://github.com/horizon-rust/horizonmatica) (`keksi2k` and contributors), which credits [Litematica](https://github.com/maruohon/litematica) by **masa (maruohon)** &amp; **Sakura-Ryoko** and Litematica Printer by **aleksilassila**. No code was copied from LGPL Litematica itself. See [`LICENSE`](LICENSE) and [`NOTICE`](NOTICE).

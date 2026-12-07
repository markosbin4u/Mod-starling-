# `schem-core`

Game-independent Rust schematic engine for **Starling Mods** (Stage 1), with **no game/engine dependencies** (`std` + pure-Rust `flate2` for gzip/zlib) and `#![forbid(unsafe_code)]`.

- **Formats:** Litematica `.litematic` v1–v7 (including SubVersion 1 LSB-first bit entries that straddle `u64` boundaries and negative region `Size`), Sponge `.schem` v1–v3 (LEB128 varints, v3 `Blocks.Palette`/`Blocks.Data`), vanilla structure `.nbt` (`palette` or first `palettes`, unlisted cells = `structure_void`), and legacy MCEdit `.schematic` (1.12 ID/data table).
- **Geometry &amp; placement:** checked region extents, area boxes without `i32` overflow, `Placement` with property-aware `Rotation` / `Mirror` and `LayerMode` (`All`, `Single`, `Above`, `Below`, `Range`).
- **Materials &amp; verification:** `items_for_state` (double slabs, snow layers, candles, pickles, petals, multiface veins; upper door halves &amp; bed heads don't double-count), `planted_by` crop→seed/item mapping, fluid→bucket mapping, and `verify::classify` / `Tally`.
- **Reports:** `report::analyze_bytes` emits canonical `schem.report.v1` JSON that is **byte-for-byte identical** to `tools/schem.py`, plus Markdown.

## Deliberate scope choice

The auto-build **`printer` planner is omitted** from this crate. Parsing, material lists, layer guides, and verification help builders without auto-placing blocks or risking server anti-cheat / community `#mods` rule issues.

## Attribution

Adapted from the game-independent `core.rs` of the MIT-licensed Litematica Horizon port / [Horizonmatica](https://github.com/horizon-rust/horizonmatica) (`keksi2k` and contributors), which credits [Litematica](https://github.com/maruohon/litematica) by **masa (maruohon)** &amp; **Sakura-Ryoko** and Litematica Printer by **aleksilassila**. No code was copied from LGPL Litematica itself. See [`LICENSE`](LICENSE) and [`NOTICE`](NOTICE).

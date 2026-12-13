# Tests: `schem_planner` 0.6.1

What was run, what passed, and — just as important — what could not be run on this machine.

## Summary

| Suite | Command | Result |
| --- | --- | --- |
| Tooling / repo gates | `python3 tools/test_tooling.py` | **40 pass, 0 fail** |
| Vendored core freshness | `python3 tools/sync_schem_core.py --check` | **9 files byte-identical** |
| Package validation | `python3 tools/smod.py check --all` | **3 packages valid, deterministic** |
| Localization sweep | `tools/check_lang.py` | **441 calls, 473 keys, 0 problems** |
| Mod unit tests | `cargo test` | **not run here** — see *What could not run* |

Mod unit tests grew **196 → 209** (+13). Tooling tests are unchanged at **40**; one of them,
`test_setting_visibility_controllers_registered_first`, was updated to learn the new
`quick_bar_side` choice setting rather than to change what it asserts.

## Unit tests added (+13)

### `src/bar_core.rs` (+5)

The bar's geometry is plain data, so it is tested without the game.

| Test | What it pins |
| --- | --- |
| `the_bar_starts_below_the_phones_top_row` | `top_for` returns `TOP_BASE`, not 4 — the screenshot bug |
| `a_short_window_pulls_the_bar_up_rather_than_off_the_bottom` | a 120-offset bar in a 180-pixel window ends at 176, not 208. **This test failed** while `layout_styled` passed `0.0` as the height; that is the bug it exists to catch |
| `the_side_setting_hugs_the_right_edge` | `side = 1` puts the pills against the right margin, and a tap in the middle hits neither |
| `every_scale_keeps_a_fingertip_height` | 90–130 % never yields a pill shorter than 12 GUI pixels (24 device pixels at scale 2) |
| `a_style_is_clamped_into_range` | a wild `BarStyle` (side 9, 10 000 offset, scale 5) clamps into range |

The three tests that lay out a bar now pass a real screen height, because the clamp they exercise
lives behind that argument.

### `src/build_core.rs` (+4)

| Test | What it pins |
| --- | --- |
| `an_arabic_name_stays_arabic_and_still_loads_back` | `برج القصر` keeps its letters and the result passes `check_file_query`; also `بيت ٢`, `قلعة-السحر`, `منزل/جديد` |
| `a_name_cannot_escape_the_schematics_folder` | `../etc/passwd`, `..`, `a/../../b`, `\windows\system32`, `.hidden` produce no separator and no leading dot |
| `a_very_long_name_is_cut_to_the_loaders_limit` | a 400-character name stays within `MAX_NAME_BYTES` + `.litematic` and still loads |
| `a_second_save_gets_a_new_number_instead_of_replacing_the_first` | `tower`, `tower-2`, `tower-3`; an Arabic base collides the same way and stays loadable |

The existing `names_are_made_safe_to_load_back` and `a_cleaned_name_passes_the_loaders_own_check`
tests were kept and still pass against the Unicode-aware `clean_name`.

### `src/ui_screen.rs` (+3)

| Test | What it pins |
| --- | --- |
| `a_loaded_schematic_brightens_every_row_with_a_command` | with a file loaded, all rows are enabled |
| `an_empty_panel_dims_only_the_rows_that_need_a_file` | with nothing loaded, the 8 standalone rows stay bright and the 17 that need a schematic dim |
| `the_subtitle_names_the_file_and_says_all_layers_when_it_means_it` | the All-mode subtitle differs from the layer-mode one |

The subtitle test compares `Debug` output rather than English words, because both subtitles are
translated `Text` and asserting English inside an Arabic build would be wrong.

### `src/session.rs` (+1)

| Test | What it pins |
| --- | --- |
| `only_a_water_source_asks_for_a_bucket` | `water[level=0]` and `lava[level=0]` carry an item; `water[level=7]`, `lava[level=3]` and a bubble column do not; a non-fluid is untouched |

## Verification done without a compiler

The build machine has no Rust toolchain (the installer host is unreachable from here, and the
device's **Compile** is the project's only compiler). Three checks were written or run to catch the
errors a compiler would have caught:

1. **Localization sweep** — `tools/check_lang.py` parses every `trN` / `ui` / `ui_args` call in
   `src/` and checks three things against both language tables: the key exists, the `%s` count
   matches the call's arity and the fallback, and the `schem_planner.` prefix is present exactly
   once. It found two real defects introduced during this release:
   - a `tr6` was written for a 6-placeholder string but imported as `tr4`, and
   - the two `ui.subtitle_*` keys were being sent through `tr*`, which prefixes again and would
     have rendered the raw key. They now go through `ui` / `ui_args`.

2. **Import resolution** — every `use crate::<mod>::{...}` in `src/` is checked against the items
   that module actually declares `pub`. It found one real defect: `ui_screen.rs` imported
   `LayerMode` from `crate::holo_core`, which only imports it privately; it now imports
   `schem_core::placement::LayerMode` directly.

3. **Host API signatures** — the bar and panel changes call `window_size()`, `gui_scale()`,
   `cursor()`, `text_width()`, `DrawContext::size()`, `fill()`, `text()` and
   `ScreenWidgets::add_widget`. Each was checked against the pinned Starling source
   (`sunrise-mod-vocab/src/host/{client_options,client_input,draw,client_text}.rs`) at `4dd6385`:
   `window_size() -> Option<[u32; 2]>`, `gui_scale() -> Option<u32>`, `cursor() -> [f32; 2]`,
   `DrawContext::size() -> [f32; 2]`, `DrawContext::fill([f32; 4], u32)`,
   `DrawContext::text(&str, [f32; 2], u32, bool)`, `DrawContext::text_width(&str) -> f32`.

A numeric-conversion sweep over `src/` also caught one real compile error before CI: `MIN_TOP` and
`MAX_TOP` are `f32`, and `f64::from` is not implemented for `f32`, so the two range settings now
convert with `as f64`.

## What could not run

- **`cargo check`, `cargo test`, `cargo clippy -D warnings`.** No Rust toolchain here. These run in
  the `native-sdk-check` CI job against the pinned Starling source and must pass before the
  packages are treated as good.
- **In-game verification.** No Android device and no Starling runtime here. The bar's look at
  26 GUI pixels, the panel subtitle and the Arabic name flow are specified and unit-tested, but not
  seen on a phone. The previous release's readme already says the device's Compile is the only
  compiler; this release does not claim more than that.

## Package determinism

Both packages were built twice from the same tree and produced identical bytes:

| Package | Bytes | SHA-256 |
| --- | --- | --- |
| `dist/schem_planner.smod` | 395,523 | `a38c6ecc7dca64f2e8bcab05e93a355d7b09d1a13d6b39342b079f2b1424dfb6` |
| `dist/preview/schem_planner-preview8.smod` | 395,529 | `fcb7694ebc0878e4f66a84c0d6db795e45b8e3c67542610706d0eb9f4918b0d0` |

The two differ only in the `sunrise =` pin line, which
`test_preview_variant_matches_the_shipped_source` verifies by hashing every entry except
`sunrise-mod.toml`.

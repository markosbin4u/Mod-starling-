# Tests: `schem_planner` 0.6.1

What was run, what passed, and — just as important — what could not be run on this machine.

## Summary

| Suite | Command | Result |
| --- | --- | --- |
| Tooling / repo gates | `python3 tools/test_tooling.py` | **40 pass, 0 fail** |
| Vendored core freshness | `python3 tools/sync_schem_core.py --check` | **9 files byte-identical** |
| Package validation | `python3 tools/smod.py check --all` | **3 packages valid, deterministic** |
| Localization sweep | `tools/check_lang.py` | **441 calls, 473 keys, 0 problems** |
| Mod unit tests | `cargo test` | **212 pass** (CI `native-sdk-check`, run `49864738355`) |

Mod unit tests grew **196 → 212** (+16). Tooling tests are unchanged at **40**; one of them,
`test_setting_visibility_controllers_registered_first`, was updated to learn the new
`quick_bar_side` choice setting rather than to change what it asserts.

## Unit tests added (+16)

### `src/bar_core.rs` (+7)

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

### `src/bar_core.rs` — the paint/tap agreement (+2, 0.6.2 audit)

| Test | What it pins |
| --- | --- |
| `a_truncated_measurement_would_shut_out_the_painted_edge` | 0.6.1 measured the bar twice: `draw_bar` with `DrawContext::text_width` (`f32`) and `mouse_button_pre` with `ClientHost::text_width` (the same metric as `i32`, i.e. truncated). For a label with a fractional advance the painted pill ran up to one pixel past the one a tap tested, so the label's last column was dead. The test demonstrates both halves — the shared measurement admits the painted edge, the truncated one does not — so the regression cannot come back silently |
| `a_label_only_answers_for_its_own_width` | `bar_core::width_of` is the one place a label finds its slot in the width array, so the paint and the tap cannot spell that lookup differently; an unknown label answers `0.0` and is padded to `MIN_W` rather than borrowing a neighbour's width |

Both paths now read `Shared::bar_widths`, which measures the four labels once with
`ClientHost::text_width` and caches them in a `Mutex<[Option<f32>; 4]>`. One measurement feeds one
layout, so the painted pill and the tappable pill are the same rectangle by construction instead
of by two functions happening to agree. The cache also keeps the 60 fps draw path allocation-free:
it previously built nothing, and re-measuring per frame would have built four `Text`s each frame.

### `src/commands.rs` (+1) — the layer-step fix

| Test | What it pins |
| --- | --- |
| `every_layer_step_leaves_an_all_pinned_display` | `leave_all_for_step` is the one rule all four stepping paths consult. An `All`-pinned display answers `Some(Layer)`; a display already on one layer answers `None` (its choice is kept); a turned-off ghost answers `None` (it is never forced back on). Before this, `/schem layer next|prev` and the Controls `LayerPrev`/`LayerNext`/`LayerAtFeet` buttons changed the build layer while the ghost kept drawing every storey, so the step was invisible |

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

CI then found four more that no local check could see. They are fixed and the gate is green:

| Where | Finding | Fix |
| --- | --- | --- |
| `commands.rs` | `E0594`: `apply_layer`'s closure held `&Session` and assigned `holo_mode_override` | the closure returns `(LayerMode, Option<HoloMode>)`; `apply_layer` applies the override while the session is still `&mut` |
| `lib.rs` | `E0782`: `&mut mod_api::DrawContext` — a trait, not a type | `&mut dyn mod_api::DrawContext`, matching `GuiLayerDraw` |
| `ui_screen.rs` | `-D warnings`: unused `host` parameter in `mount` | `mount` reads the subtitle from `shared`, so the parameter is gone |
| `ui_screen.rs` | `-D warnings`: unused `ui_paint::self` import | dropped; the tests already used the full path |
| `bar_core.rs` | test failure: `!inside(split[0].rect, ...)` — the test's own arithmetic was wrong. `20.5 × 5 = 102.5` on "Panel" cleared `MAX_W` (96), so *both* layouts clamped to the same width and the "old" pill was never narrower | measure `10.5` per character instead: `52.5` padded to `58.5` sits inside the range, and the truncated `58.0` still stops half a pixel short |
| `bar_core.rs` | `clippy::needless_borrow`: `painted(&BUTTONS[0].label)` | `painted(BUTTONS[0].label)` — `BUTTONS[0].label` is already `&'static str` |

The second row is worth keeping in mind: a geometry test that silently lands on a clamp passes or
fails for the wrong reason. The test now asserts the padded width is inside `MIN_W..MAX_W` before
it compares the two layouts, so an out-of-range fixture fails loudly instead of quietly.

## Input routing on a phone (audited, not guessed)

The 0.6.2 audit read the pinned Starling source (`4dd6385`) to answer one question: **can a tap
reach the quick bar?** It cannot, and the reason is in the client, not in this mod.

| Surface | What a tap becomes |
| --- | --- |
| A screen, modal or prompt | `android_menu_touch` synthesizes a `WindowEvent::MouseInput`, so `screen_mouse_button_pressed_pre` and `mouse_button_pre` both fire. The mod's own dashboard, materials grid and file picker are reachable |
| Play, direct touch | `android_virtual_touch` to `relative_touch`: camera turn and virtual-cursor movement. No window event, no mouse event |
| Play, virtual mouse press | `android_virtual_mouse_clicks` presses the button but dispatches the click only `if in_menu { return; }` - in a world it does not reach the hook |
| Play, Touch Controls button | `android_dispatch_custom_token` to `mod_mappings_button` to `ModKeys::button` to a click count the mod drains with `consume_click`. **This is the path the mod's 14 Controls mappings use** |

So the bar is a keyboard-and-mouse surface, and the phone path is the panel: a Touch Controls
button bound to `open_panel`, then taps inside the dashboard, which is a screen. Nothing in
`sunrise-mod-vocab`'s hooks exposes a touch event during play (there are ~700 hook files and
`key_mapping_pre` is "physical keys and mouse only"); inventing one is not this release's job.

The hook's own doc comment now says this, so a later reader does not "fix" the bar with geometry.

## What could not run here

- **`cargo check`, `cargo test`, `cargo clippy -D warnings`.** No Rust toolchain on this machine, so
  none of these could be run locally. They *have* now run in CI
  (`native-sdk-check`, run `49864738355`, **success**): `cargo check --all-targets`,
  `cargo test --all-targets` (212 + 5 + 10 tests, 0 failed) and
  `cargo clippy --all-targets -- -D warnings` all pass against the pinned Starling source.
- **In-game verification.** No Android device and no Starling runtime here. The bar's look at
  26 GUI pixels, the panel subtitle and the Arabic name flow are specified and unit-tested, but not
  seen on a phone. The previous release's readme already says the device's Compile is the only
  compiler; this release does not claim more than that.

## In-game release checklist

Test these on the Starling build matching the package before sharing it as a release:

1. In a local world, create a small two-storey selection. Pick both corners using Use, then repeat using `/schem create corner`. Verify separate `selection.litematic` and `selection-2.litematic` files in a fresh schematic folder.
2. Open the files picker in a short landscape window, navigate multiple pages, and tap a file. Check the selected filename and that the hologram renders. Repeat on a server without mod support for the client preview.
3. On both paths, use the dashboard's Layer Up/Down cards with the ghost initially showing all blocks. Check that it shows the selected level, not the whole structure.
4. Start a larger scan and change dimension before it finishes. Verify it cancels rather than saving blocks from the destination dimension.
5. At the highest GUI scale, check the dashboard cards, tabs, file picker and quick bar. The HUD bar may omit buttons that do not fit; the dashboard remains the alternative to the HUD bar.

These are device acceptance checks, not claims of an in-game test run.

## Package determinism

Both packages were built twice from the same tree and produced identical bytes:

| Package | Bytes | SHA-256 |
| --- | --- | --- |
| `dist/schem_planner.smod` | 398,995 | `54f11ab1ec3623415e52af8b8e2b70eb903607a1aaaa072022f5d198c2e78448` |
| `dist/preview/schem_planner-preview8.smod` | 399,001 | `171b3f7591be65bd1b2cc9bc46f7bb84332091c345ad4afb3819c96223cd5c64` |

The two differ only in the `sunrise =` pin line, which
`test_preview_variant_matches_the_shipped_source` verifies by hashing every entry except
`sunrise-mod.toml`.

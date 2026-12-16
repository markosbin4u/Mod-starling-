# Changes: `schem_planner` 0.6.1

Released 2026-12-06. Source-only release built from `mods/schem_planner/` in this repository;
both packages carry the same sources and differ only in the Starling pin.

| Package | File | Pin |
| --- | --- | --- |
| Stable | `dist/schem_planner.smod` | Starling v0.9.2 (`4dd6385`) |
| Preview 8 | `dist/preview/schem_planner-preview8.smod` | `7a34d592` |

**Note on the input file.** The brief for this release named an input artifact
`schem_planner_1.smod`. Nothing by that name was attached to the workspace, so this release was
built from the repository source instead. That source was first verified byte-for-byte against
`dist/schem_planner.smod` as shipped for 0.6.0, so the tree this release starts from is the exact
0.6.0 source and not a re-typed copy.

Every item below is a change to that source. Two of them (A7 and A4) are new behaviour with new
settings and new strings; the rest are fixes.

---

## Bug fixes

### B1 — the touch bar sat under the phone's own top buttons (A7)

The quick bar started at `MARGIN_X` — 4 GUI pixels — so the first pill drew underneath the system
chat / pause / settings row on a Galaxy A05 and the **Schematics** label was half unreadable. The
screenshot in the report shows exactly that.

- `bar_core::top_for` now starts at `TOP_BASE` (26 GUI pixels) plus the player's own offset.
- The bar is clamped so it can never run off the bottom of a short window: a 180-pixel window pulls
  a 120-offset bar back up to 114, and the last pill ends at 176 rather than 208.
- `layout_styled` takes the screen height so that clamp actually runs. It previously passed `0.0`,
  which switched the clamp off; the regression test
  `a_short_window_pulls_the_bar_up_rather_than_off_the_bottom` covers it.

### B1 — a second `/schem create` save silently replaced the first

`build.rs::save` wrote `config/schematics/<name>.litematic` with `fs::write`, which truncates.

- Names now go through `build_core::unique_name`: `tower`, then `tower-2`, `tower-3`, and so on.
- The write uses `OpenOptions::create_new`, so even a file created between the check and the write
  is refused rather than replaced.
- After 999 collisions the name falls back to a short stable marker instead of looping.

### B2 — every Arabic name became `selection.litematic`

`clean_name` kept only `is_ascii_alphanumeric`, so `برج القصر` cleaned to the empty string, fell back
to `selection`, and then collided with itself on every save.

- `clean_name` now keeps a letter in any script (`char::is_alphanumeric`) and lower-cases only where
  the script has case. `برج القصر` → `برج-القصر`; `My Tower` → `my-tower`;
  `../etc/passwd` → `etc-passwd`.
- Names are capped at `MAX_NAME_BYTES` (96) on a character boundary, so `<name>.litematic` stays
  inside the 255-byte limit the loader enforces.
- Every produced name is asserted to pass `schem_core::plan::check_file_query`, i.e. to be a file
  the mod can open again.

### B1 — every scan was attributed to the mod's author

`Scan` carried the literal `"markosbin4u"` as the file's `Author`. The scan flow is client-side and
`player_name` is a server-side read, so the client has no name to copy.

- `Scan.author` is now an empty string on the client. The format already treats an empty author as
  "unknown"; a wrong name was worse than none.

### A8 — "shulkers" was written "shulk", and a pond asked for 1,578 water buckets

- The material wording keys now say **shulkers** in both languages
  (`msg.panel_items_both`, `sidebar.need_scope_shulk`, `sidebar.need_shulk`).
- Only a fluid **source** carries an item now. A `level` other than `0` is flowing water or lava and
  contributes no bucket; a bubble column is made by soul sand or magma and contributes none either.
  `session::fluid_carries_item` states the rule once and both the live mapping and the cached place
  costs consult it, so the two can no longer disagree.

### C — `/schemlocal mirror` could not tell you which axis it used

The mirror cycle has three states, not four, and the message was the same sentence every time.

- The cycle is now `None → LeftRight → FrontBack → None` over `% 3`, matching the three `Mirror`
  values. `% 4` used to send the fourth tap to an index that folded back to `None`, so every fourth
  tap silently did nothing.
- The reply names the state (`Mirror: flip Z (left/right).`), reusing the existing
  `msg.mirrored` / `msg.mirror.*` strings rather than adding new ones.

### Bug 1 — a finished scan was never removed from the tick list

`Builds::tick` filtered its in-flight list on the scan's corners, but "armed" is not the same as
"scan taken", so completed rows stayed. Rows are now removed by uuid only.

### Bug 2 — a layer step left the hologram in All mode

When the player had restored All-mode, `schem layer step 1` changed the layer but the effective mode
still said All, so nothing looked different. `apply_layer` now sets
`holo_mode_override = Some(HoloMode::Layer)`; `/schem holo default` clears it.

---

## New behaviour

### A7 — the touch bar is configurable

Four new **HUD** settings, all read through one `BarStyle`:

| Setting | Values | Default |
| --- | --- | --- |
| `quick_bar` | on / off | on |
| `quick_bar_side` | left / right | left |
| `quick_bar_top` | 0–120, step 4 | 0 |
| `quick_bar_scale` | 90–130 %, step 5 | 100 % |

Every default reproduces the 0.6.0 look apart from the vertical start, which is the bug fix above.
The bar has no player-name label and no new strings beyond its own setting labels and tooltips.

### A4 — the panel says what is loaded

The dashboard's subtitle was always the "no schematic" hint. With a client hologram active it now
names the file, its size, its dimension and the layer on show:
`tower.litematic | 10x8x12 | Overworld | Layer 64`. When the display mode ignores the layer filter
it says **all layers** instead of naming a layer that is not what you are looking at.

The subtitle comes from the same `HoloSync` snapshot the ghost draws from, so the panel cannot name
a file the ghost is not showing.

Rows that would only answer "no placement" are now dimmed when nothing is loaded, and the eight
rows that work on their own stay bright: load, loaded, create, create cancel, folder, HUD, sort and
step size.

### B4 — the notice and the readmes are honest about auto-place

`NOTICE` used to say the auto-build planner was "intentionally NOT ported or shipped", which was
true of Litematica Printer's code but misleading about this mod's own auto-placer.

- The notice now lists, separately, what is **not** shipped (Printer's `printer` planner, nothing
  derived from it) and what **is** shipped (this project's own opt-in auto-placer).
- The auto-placer is off per player by default, needs `/schem auto on` and the Settings toggle, and
  the notice says plainly that many servers forbid auto-placing and that using it is the player's
  own risk.
- `/schemlocal` places nothing and the notice says so.
- The English and Arabic readmes carry the same warning.

### B3 — documentation pinned to the Starling this actually builds against

`README.md` and `README_AR.md` now name Starling **v0.9.2 (`4dd6385`)** as the target and
`v0.6.1` as the package version, and state which of the two packages to install.

---

## Verification

The build machine has no Rust toolchain, so the Rust gate ran in CI against the pinned Starling
source: `cargo check`, `cargo test` and `cargo clippy --all-targets -- -D warnings` all pass
(`native-sdk-check`, run `49169478216`, success). Details and the full ledger are in
[`TESTS.md`](TESTS.md).

- `python3 tools/test_tooling.py` — **40 / 40 pass.**
- `python3 tools/sync_schem_core.py --check` — 9 files byte-identical.
- `python3 tools/smod.py check --all` — all three packages validate, deterministic.
- `python3 tools/smod.py build schem_planner` and
  `python3 tools/build_preview_variant.py schem_planner --preview-commit 7a34d59…` — both packages
  built from one source tree.
- Mod unit tests: **196 → 212** (+16): bar 7 + commands 1, build core 4, panel 3, session 1.
- Language keys: **462 → 473**, paired in `en_us` and `ar_sa`, `%s` arity checked.

CI found four things no local check could see, all now fixed: a closure that held `&Session` while
assigning to it, `&mut DrawContext` where a trait object was needed, and two unused-item warnings
under `-D warnings`. The green run above is after those fixes.

---

## 0.6.2 audit — the quick bar's tap rectangles and the phone path

A second pass over the shipped 0.6.1 with the pinned Starling source open, answering two
questions: does a tap land where the pill was painted, and can a phone tap the bar at all.

### Fixed — the painted pill and the tappable one were measured differently

`draw_bar` laid the pills out with `DrawContext::text_width`, the font's unrounded `f32`.
`mouse_button_pre` laid them out again with `ClientHost::text_width`, which is the same metric
**truncated to `i32`**. Any label whose glyph advances sum to a fraction painted a pill up to one
pixel wider than the rectangle a tap tested, so the label's rightmost column did nothing.

Both paths now read `Shared::bar_widths`, which measures the four labels once with
`ClientHost::text_width` and caches them. One measurement feeds one layout, so the painted pill
and the tappable pill are the same rectangle by construction. The cache also keeps the 60 fps draw
path allocation-free: measuring in `draw_bar` per frame would have built four `Text`s a frame.
`bar_core::width_of` is the single label-to-slot lookup both paths share.

`a_truncated_measurement_would_shut_out_the_painted_edge` demonstrates both halves — the shared
measurement admits the painted edge, the truncated one does not — and
`a_label_only_answers_for_its_own_width` pins the lookup. The geometry test's first draft sat on
`MAX_W`, where both layouts clamped to the same width and the test proved nothing; it now asserts
its fixture is inside `MIN_W..MAX_W`, which CI caught (`clippy::needless_borrow` too).

### Fixed — Prev / Next looked dead unless you used the chat command

This is the report "the layers do not work". A layer step has two halves: which layer is *built*
(`session.layer_mode`) and which layers are *drawn* (`HoloMode`). Every stepping path changed the
first. Only one changed the second.

| Path | Changes `layer_mode` | Leaves an `All`-pinned display |
| --- | --- | --- |
| `/schem layer step N` | yes | **yes**, since 0.6.1 |
| `/schem layer next` / `prev` (the panel's `[Next >]` / `[< Prev]`) | yes | no |
| Controls / touch button `LayerPrev` / `LayerNext` | yes | no |
| Controls / touch button `LayerAtFeet` | yes | no |

So on a phone — where the panel and the touch buttons are the only ways in — pressing Next moved
the build layer while the ghost kept drawing every storey, and the step was invisible. It read as
the mod ignoring the button.

`leave_all_for_step` is now the single rule all four paths consult: an `All`-pinned display drops
to `Layer` on a step, a display already on one layer keeps its choice, and a turned-off ghost is
never forced back on. `/schem layer all` still restores the whole build, and the page up/down
origin shift deliberately does **not** leave `All`, because there the entire build moves.

### Fixed — a comment that claimed the wrong reason for the `ceil`

The tap path divides the window by the applied GUI scale and rounds up. A comment said this
matched "what vanilla does". It matches `GuiSize::new`, which is what `DrawContext::size` already
returns, so the two agree — but the note now names the real mechanism instead of a convention.

### Documented, not changed — the bar is a keyboard-and-mouse surface on a phone

Auditing the pinned source settled a question 0.6.1 left implicit. A tap during play never
becomes a window `MouseInput`: direct touch turns the camera and moves the virtual cursor, and the
virtual mouse dispatches its click only while a screen is open. The paths that *do* work:

- **Screens** — `android_menu_touch` synthesizes `WindowEvent::MouseInput`, so the mod's dashboard,
  materials grid and file picker take taps normally.
- **Touch Controls buttons** — a button bound to one of this mod's 14 mappings goes
  `android_dispatch_custom_token` → `mod_mappings_button` → `ModKeys::button` → the `consume_click`
  the mod already drains.

So on a phone the panel is opened from a Touch Controls button bound to `open_panel`, and every
card is tapped inside the screen. No geometry change can fix the bar because the gap is input
routing, and `sunrise-mod-vocab` exposes no touch event during play to hook. The doc comment on
`mouse_button_pre` and a table in `TESTS.md` now say so, so a later reader does not retry it.

### Not changed

The panel's `ScreenView.rect` layout, the four bar commands, the `ceil` rounding and every
localized string were re-checked against the pinned source and found correct.


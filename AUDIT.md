# Full audit of schem_planner — findings

Branch `arena/22a9fd55-mod-starling` from `a3a8009`. No local `cargo`/`rustc`, and
rust-lang.org is unreachable from the sandbox, so every compile check runs in CI
(`native-sdk-check`). Findings below come from reading source and from arithmetic simulation.

Severity: **S1** feature unusable, **S2** visibly wrong on a phone, **S3** papercut, **S4** polish.

## S1 — the materials screen cannot leave page 1

`ui_materials_screen.rs`

- `mouse_clicked` does `self.model.page(0).get(index)`, but `index` comes from `layout.hit`,
  which is a row index **on the current page**. On page 2 the tap loads the wrong material.
- `ScrolledWidget::draw` passes a literal `page = 0` to `paint` and `paint_icons`, so the
  model is asked for page 1 every frame regardless of what the player did.
- `MaterialsScreen` has no `page` field, and `Hit` has no next/prev variant.
- The footer's page counter is derived only from the window, so it is right by luck while
  the rows can never move.

Result: a build whose material list is longer than nine shows nine and the rest are
unreachable.

## S1 — every key press opens a screen

`lib.rs input_key`: `let screen = if event.key == "key.keyboard.n" { Materials } else { Dashboard };`
There is no arm for "any other key", so `E`, `T`, `F3`, space and every movement key open
the dashboard. The comment above says `M` opens the dashboard; `M` is never tested.
`ControlAction::OpenPanel` (default `m`) is a separate path, so adding the `M` test costs
nothing.

## S1 — `N` is bound twice

`controls.rs` binds `toggle_auto` to `key.keyboard.n`; `lib.rs` opens the materials screen on
`n`. Whichever handler the host runs first wins, so `N` is unpredictable. `N` must be one thing.

## S2 — the footer detail line is drawn inside the Done button

`paint` places the "gather this first" line at `done[0]`, the left edge of the Done button,
on the button's centre line. Done is centred and 60–120 wide; the string is ~30 characters at
5 px. The text starts inside the button and runs through it and off the panel.

## S2 — rows are drawn over the tabs

`for_window` lays rows from `list_y` regardless of the room left above the tabs. Nine rows need
170 px; a 180-px phone clamps the panel to 172 px. The previous branch clipped rows against the
**Done bar**, which keeps them off Done but still lets them run into the tab strip. The clip must
be against the tabs: header, rows, tabs, footer, in that order.

## S2 — a short page still paints live row bevels

`Layout` always yields nine rects. `paint` skips the ones with no material, but the previous
loop's bevel is still emitted for every rect, so the tail of the last page reads as rows that
lost their text.

## S3 — two sources of truth for the page

`page()` clamps through `window()`, while `paint` writes the counter from a second `window()`
call. When the list shrinks under the player the counter and the rows can disagree. The page
must be clamped once, in the screen.

## S3 — the row index is used as the icon rotation seed

`canvas.item(&stack, at, index as i32)` re-rolls the same item's render between pages.

## S3 — `mod.json` counts were stale — FIXED

`summary_en` and `summary_ar` said "390 paired en_us / ar_sa strings"; both lang files hold 422.
Updated. The "Easy Place ON by default" claim was checked and is **true**: `session.rs:159` sets
`easy_place_default: true` and `easy_place_allow: true` at `158`, so the audit note that doubted it
was wrong and is withdrawn here.

## S1 — the dashboard's Materials row never opened the list — FIXED

`ui_core::ROWS` gave the row `command: "schem materials"` and nothing else, and `ui_screen`'s
`Send` action only ever called `send_chat`. Tapping **Materials** closed the panel and printed a
chat dump, so the icon list the dashboard was supposed to lead to was unreachable from the
dashboard: only the `N` key or a chat button got there. `Row` now carries an
`Option<&'static str>` screen id, the row names `ui_materials_screen::SCREEN_ID`, and the action
closes the panel and opens the screen. The command stays as the fallback for chat buttons, and a
test asserts a screen row never loses it.

## S2 — the "Layer +1" pill did not step a layer — FIXED

`bar_core::BUTTONS[2]` was labelled `Layer +1` and sent bare `schem layer`, which sets a layer
*mode*; it moves nothing. It now sends `schem layer step 1`, the command the tree already
registers for exactly one step.

## Command-tree check (new, done)

Every command string the dashboard and touch bar can send — 16 of them — was matched against the
70 usages registered in `commands.rs` plus the seven `/schemlocal` usages in `holo.rs`. All
resolve. `/schemlocal` is registered in `holo.rs`, not `commands.rs`, so a check that only reads
the one file reports a false positive.

## S4 — doc drift

`materials.rs` still says "as a grid of real item icons"; `ui_materials_screen.rs` still says
"the grid is the index; the list is the page". Both went away two branches ago.

## Checked and sound

- Lang parity: 422 keys each, identical sets.
- `Materials::page` slicing is clamped; no panic on an empty list.
- `window()` clamps a page past the end onto the last page.
- Rotate no-drift is covered by an existing test.
- No triangles: `ui_paint` emits only Fill/Gradient/Surface/Text/Icon.

## S2 — the materials screen was English on an Arabic phone — FIXED

Every string on `ui_materials_screen` was a literal: the header, both tabs, the detail line, and
the Done button, which had no label at all and was a bare coloured bar. The mod ships
`require_bilingual`, 422 paired keys, and a tooling test for `%s` arity, so this screen was the
one surface outside that guarantee.

Fixed by adding `text::ui_args` (a `ui.*` key with arguments; `tr` would double the prefix) and
ten keys with matching `%s` counts. The count at the right of a row is a bare number now: it used
to print `OK 100`, and "OK" is an English word in an Arabic row.

## S3 — the last vanilla greys clashed with the warm palette — FIXED

`TAB_ON`, `TAB_OFF` and `DONE_BG` were still `0xFF_C6C6C6` / `0xFF_747474` / `0xFF_8B8B8B` while
the panel, rows and dashboard had moved to the warm slate. Retuned to slate and olive.

## Found by CI, not by reading (worth recording)

- `Op::Text` takes `Text`, not `String`; the count needed a wrapper at the call site.
- Making the screen localised turned `Material::badge` and `Material::details` into dead code,
  which is an error under `-D warnings`. Both removed; their tests now assert the numbers the
  screen draws rather than the sentences they used to build.

## Still open after this pass

- The icon rotation seed is still the row index, so the same item changes render between pages.
- `docs/ROADMAP.md` and `CHANGELOG.md` carry historical counts (380 keys, 79 tests) that were
  correct when written; they are history, not claims about HEAD, so they are left alone.
- The `M`/`N` keys are documented in both READMEs but not in `mod.json`'s summary.

## Done in this pass

- Done label on the list now uses vanilla's `gui.done` instead of our own word.
- Swept all three screen files: no hardcoded `Text::literal` phrases remain.

## What was NOT changed, and why

- **Version number.** `Cargo.toml` says `0.5.1`. These fixes are release-worthy, but a version is
  a promise about a package people download, and the number was never confirmed. Left alone.
- **`docs/ROADMAP.md` / `CHANGELOG.md` historical counts** (380 keys, 79 tests). Those were true
  when written and are history, not claims about HEAD.
- **`schem_core` vendored copy.** Generated by `tools/sync_schem_core.py`; edit `rust/schem-core`
  only. Untouched.
- **The save file schema.** `holo_save.rs` is unrelated to the prefs this pass touched, and its
  loader already refuses a row with more columns than it knows rather than dropping them.

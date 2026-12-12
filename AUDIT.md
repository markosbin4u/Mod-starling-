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

## S3 — `mod.json` claims are stale

`summary_en` still promises "Easy Place ON by default" and "390 paired en_us / ar_sa strings";
the lang files hold 422 keys each. `features_en` promises four HUD items; check the code.

## S4 — doc drift

`materials.rs` still says "as a grid of real item icons"; `ui_materials_screen.rs` still says
"the grid is the index; the list is the page". Both went away two branches ago.

## Checked and sound

- Lang parity: 422 keys each, identical sets.
- `Materials::page` slicing is clamped; no panic on an empty list.
- `window()` clamps a page past the end onto the last page.
- Rotate no-drift is covered by an existing test.
- No triangles: `ui_paint` emits only Fill/Gradient/Surface/Text/Icon.

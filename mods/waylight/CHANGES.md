# Waylight 0.7.0 checklist

Paths below are relative to `mods/waylight` unless specified. DONE means implemented, not device-tested.

| Item | Status | Implementation / limit |
| --- | --- | --- |
| A.1 | DONE | `src/icons.rs:23–248`, `assets/waylight/textures/gui/sprites/icon_*.png`: original four-color, transparent pixel art with a dark outline. |
| A.2 | DONE | `src/icons.rs:4–22`: preserved IDs 0–8 and appended Bed, Battle and Forest at 9–11. Inspected enlarged 16 px and 9 px nearest-neighbor renders. |
| A.3 | DONE | `src/icons.rs:23–310`, `../../tools/test_tooling.py:1325–1370`: validate outlines, palette, dimensions, tile reconstruction and PNG checksums; decode sprite and sheet RGBA and compare every pixel against the Rust rows. |
| A.4 | DONE | `src/panel.rs:235–335,406–514`, `src/core.rs:54–77`: tinted sprites in rows, selected detail and 2×6 editor picker; localized tooltips and a selected rim; death uses the red cross, no vanilla item art. |
| A.5 | DONE | `src/lib.rs:229–249`, `src/world.rs:48–114`, `assets/waylight/font/icons.json`: path **a** at full opacity; the SDK exposes `TextStyle.font` and its resource font loader resolves namespaced bitmap providers. Path **c** uses premerged tiles from the same pixels during transparency, because a see-through name tag retains an opaque front copy. The SDK also has `TextObject::Atlas` (b), but it is unnecessary; no Unicode lookalike (d) is used. |
| B.1 | DONE | `src/core.rs:81–112`, `src/world.rs:16–46`: tick-only scoring, four-tick grace, minimum 4-block / 10% replacement margin, tracked point priority and 3/5/8 cap (5 default). |
| B.2 | PARTIAL | `src/core.rs:114–126`, `src/world.rs:16–93`: six-tick interpolated icon and beam alpha with retained exit snapshots. The icon remains at reduced strength alongside a beam; text labels appear after the icon becomes readable, not with a full continuous fade, because the engine draws an opaque front copy. |
| B.3 | DONE | `src/core.rs:130–137`, `src/world.rs:54–92`: tracked name and formatted distance below the icon by default, adaptive aim cone, and optional distance on aim. |
| B.4 | DONE | `src/world.rs:66–91`, `src/lib.rs:146–190`: slight size boost and pulse for tracking, 60% icon opacity inside a 12-GUI-pixel crosshair radius, size clamp beyond 48 m, and three sizes plus a previous-sizing option that reads the stored compact preference. |
| B.5 | DONE | `src/world.rs:116–143`, `src/core.rs:140–145`: four crossed planes, 12 height slices, core and halo with a 120-quad ceiling, 16-line ground ring, near and upward fade, at most three depth-tested beams. |
| B.6 | DONE | `src/lib.rs:225–227`, `src/world.rs:145–177`, `src/core.rs:147–152`: tracked edge arrow and distance via the verified post-HUD hook and camera projection, including behind-camera direction. Does not use action bar or chat. Suppressed when the HUD is hidden or a recognized screen is open. |
| B.7 | DONE | `src/lib.rs:205–237`, `src/panel.rs:297–325`: translated death name, red cross and subtly distinct row; still uses the existing respawn location snapshot. |
| C.1 | DONE | `src/panel.rs:20–42,517–538`: split header/body on narrow layouts, bottom Close and tests for both reserved corners at all four requested sizes. |
| C.2 | DONE | `src/panel.rs:239–325,361–387`: dimension chips and metric formatting, one-tap favorite, second tap on selected row tracks or untracks, 23-pixel row hit regions. |
| C.3 | DONE | `src/panel.rs:58–130,265–296`: inactive action states, select hint, dim/inactive pager and inclusive visible range; header text is clipped in very narrow layouts. |
| C.4 | DONE | `src/core.rs:154–170`, `src/panel.rs:254–263,339–398`: fractional scroll and bounded release inertia, drag threshold and release-based taps. Uses measured `Instant` frame delta: the SDK render argument is partial tick, not an elapsed time delta. |
| C.5 | DONE | `src/panel.rs:44–56,111–165,267–289`, `src/core.rs:168–170`: named confirmation, red label, rejects expired confirmation in the click handler and resets the controls on tick. |
| C.6 | DONE | `src/panel.rs:400–514`, `src/lib.rs:242–248`: 2×6 sprite grid, rimmed swatches, live preview using the same bitmap glyph, tint and text path as a world marker, coordinates, nonblank valid name gate, initial name focus. |
| C.7 | DONE | `src/panel.rs:221–335,471–514`: stone and moss retained; 1-pixel rims and highlights, tracked color header line and row indicator, clearer secondary text; no triangles. |
| D | DONE | `src/lib.rs:129–190`, `assets/waylight/lang/{en_us,ar_sa}.json`, both READMEs: verified choice settings and toggles, preserved old compact value without rewriting, bilingual matching keys, clipped status and label regions. Phone-language appearance remains a manual check. |
| E | DONE | `src/core.rs` and `src/icons.rs` tests, layout tests in `src/panel.rs`, `../../tools/test_tooling.py`: pure policies and asset gates, old saves, unchanged commands and K, bounded render work and source scan; see TESTS.md for verification. |

# Sunrise Mod API requests

No required item is wholly blocked on this pin: the HUD hook, projection, font styling and through-wall world quads are available. The following issue covers the remaining partial fade behavior; the implementation does not try to bypass it.

## Mod API: allow a uniform opacity on both passes of a world name tag

**Starling:** v0.9.2, game 26.3, Sunrise `4dd63858a1eba1ab8d52d0f5d8912eeff2ea14ef`.

**Problem:** `WorldDrawContext::name_tag` with `see_through=true` emits a front copy with hard-coded alpha `0xFF`, and a second through-wall copy controlled by `NameTagOptions::with_faded_alpha`. Reducing `faded_alpha` does not fade a label on a visible surface. With a backdrop, its opacity is also independent. A through-wall custom-font marker therefore has to swap to rectangle geometry when dimming. A text label cannot make the same swap without reimplementing text shaping and layout.

**Request:** Add a backward-compatible `NameTagOptions::with_opacity(alpha: u8)` or equivalent global multiplier. Apply it to both text passes and the backdrop, while preserving the player's usual background opacity and the existing faded-copy behavior at the default value. At zero, skip submission without emitting visible geometry. Keep current callers unchanged unless they opt in.

**Acceptance test:** Draw a see-through name tag and custom-font glyph in front of and behind a wall. At opacity 255 both match current output, at 128 both passes and the backdrop visibly dim, and at 0 neither pass appears. Include custom font and localized text in the test.

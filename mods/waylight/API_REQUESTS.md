# Sunrise API requests — Waylight Lantern Trail

## Mod API: expose a mounted button's held-pressed visual state

Starling 0.9.2, Sunrise API 0.2. `ButtonSprites` provides normal, highlighted and disabled art. A mod cannot supply a distinct held-pressed sprite while retaining the native touch, keyboard, controller and narration behavior. Waylight keeps native buttons and uses the three supported visual states.

Please add an optional `pressed` sprite (or a read-only control state) with the visual state active only while a pointer/key is held on an enabled button. Default to the existing highlighted/normal sprite when it is omitted. Verify touch down/up, cancellation after dragging outside, keyboard/controller activation, and that disabled controls never show the pressed sprite.

## Mod API: animate a screen widget group without misaligning its hit targets

Allow a screen-owned group of native mounted controls and custom paint to share a small entrance translation and opacity. The group should share clipping with its visual bounds and automatically inverse-transform pointer hit testing. Absent that capability, Waylight animates header art without moving native controls.

## Mod API: support a uniform opacity on both name-tag passes

The through-wall name-tag path has an opaque depth-tested copy and a separately faded copy. Please expose an optional opacity affecting both copies, plus the backdrop when enabled, preserving defaults. Waylight uses one through-wall quad stamp at all opacities to avoid a glyph-to-stamp pop, and separately draws readable names with a light shadow.

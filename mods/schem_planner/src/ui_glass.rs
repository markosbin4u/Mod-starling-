//! Glass, light and motion for the dashboard: the shapes a plain rectangle cannot make.
//!
//! The canvas has no stroke, no rounded rectangle and no blur, but it has two things that get
//! there: `fill_gradient` for a surface that catches light, and `triangles` for corners that are
//! not square. This module builds both as plain data, so a test can check that a rounded corner
//! keeps eight vertices, that a rim samples the right colours and that an animation's phase is
//! always in range, with no game to draw in.
//!
//! Glass is not transparency for its own sake. Over a busy world a flat 30% black panel makes
//! text hard to read, so the panel here is layered: a faint lit top, a dark body, and a bright
//! one-pixel rim that reads as a bevel. That is what makes it look like a surface with an edge
//! rather than a translucent hole.

use mod_api::GuiVertex;

/// A straight-alpha ARGB colour.
pub type Argb = u32;
/// A rectangle in GUI pixels.
pub type Rect = [f32; 4];

/// The corner radius of the panel and of a card, in GUI pixels. Small enough to read as a
/// machined edge at phone scale, large enough to be visibly round at tablet scale.
pub const PANEL_RADIUS: f32 = 7.0;
pub const CARD_RADIUS: f32 = 4.0;

/// Corner vertices per rounded corner. Six gives a smooth arc at 4 pixels and seventy-two
/// vertices for the whole panel, which is nothing to draw and enough that no corner looks cut.
pub const CORNER_STEPS: usize = 6;

/// How far a card lifts out of the panel when the finger is on it, in GUI pixels.
pub const LIFT: f32 = 1.0;

/// A colour with its alpha replaced, for layering a wash over a known background.
pub const fn with_alpha(argb: Argb, alpha: u8) -> Argb {
    (argb & 0x00FF_FFFF) | ((alpha as u32) << 24)
}

/// Scale a colour's alpha by `percent` (0 to 100), which is how a fade is written.
pub const fn alpha_percent(argb: Argb, percent: u8) -> Argb {
    let a = (argb >> 24) & 0xFF;
    let scaled = a * percent as u32 / 100;
    (argb & 0x00FF_FFFF) | (scaled << 24)
}

/// The eight values an ease takes: a smoothstep that starts and ends at rest, so a card that
/// fades in does not stop dead at either end of the animation.
///
/// `t` is clamped to 0..=1, so a caller cannot overshoot by passing a partial tick of 1.0.
pub fn ease(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Where a value is in a loop of `period` seconds, as 0 to 1.
///
/// `elapsed` is milliseconds since the screen opened, which the caller counts from the frame's
/// partial tick. A zero period is treated as one so a mis-set constant cannot divide by zero.
pub fn phase(elapsed_ms: u64, period_ms: u64) -> f32 {
    if period_ms == 0 {
        return 0.0;
    }
    (elapsed_ms % period_ms) as f32 / period_ms as f32
}

/// A pulse from 0 to 1 and back, used for the accent's glow on the open animation.
pub fn pulse(elapsed_ms: u64, period_ms: u64) -> f32 {
    // A triangle wave, eased so the reversal is not a hard corner.
    let p = phase(elapsed_ms, period_ms);
    ease(if p < 0.5 { p * 2.0 } else { (1.0 - p) * 2.0 })
}

/// A rounded rectangle as triangles, with `argb` flat across it.
///
/// The four corners are fanned from the centre, so the whole shape is `CORNER_STEPS * 4 * 2` or
/// fewer triangles and the middle is never over-drawn. `radius` is clamped to half the shorter
/// side, so a card shorter than its radius still comes out as a closed stadium rather than
/// folding inside out.
pub fn rounded(rect: Rect, radius: f32, argb: Argb) -> Vec<[GuiVertex; 3]> {
    let [x, y, w, h] = rect;
    if w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }
    let radius = radius.max(0.0).min(w / 2.0).min(h / 2.0);
    if radius < 0.5 {
        // Too square for a corner to read: one quad is exact and cheaper.
        return quad(rect, argb, argb);
    }
    let centre = vertex([x + w / 2.0, y + h / 2.0], argb);
    let mut out = Vec::with_capacity(CORNER_STEPS * 8 + 8);
    // The rim, walked clockwise from the top-left corner's start.
    let mut points: Vec<GuiVertex> = Vec::with_capacity(CORNER_STEPS * 4 + 4);
    let corners: [(f32, f32, f32); 4] = [
        (x + radius, y + radius, std::f32::consts::PI),
        (x + w - radius, y + radius, -std::f32::consts::FRAC_PI_2),
        (x + w - radius, y + h - radius, 0.0),
        (x + radius, y + h - radius, std::f32::consts::FRAC_PI_2),
    ];
    for (cx, cy, start) in corners {
        for step in 0..=CORNER_STEPS {
            let angle = start + (step as f32 / CORNER_STEPS as f32) * std::f32::consts::FRAC_PI_2;
            points.push(vertex(
                [cx + radius * angle.cos(), cy + radius * angle.sin()],
                argb,
            ));
        }
    }
    // Fan the rim from the centre: a strip of triangles, no overdraw in the middle.
    for pair in points.windows(2) {
        out.push([centre, pair[0], pair[1]]);
    }
    out
}

/// A rounded rectangle filled with a vertical gradient, built as a fan from the centre.
///
/// Every rim vertex takes the colour its own height earns, so the ramp is continuous around the
/// shape rather than banded per corner.
pub fn rounded_gradient(rect: Rect, radius: f32, top: Argb, bottom: Argb) -> Vec<[GuiVertex; 3]> {
    let [_, y, _, h] = rect;
    if h <= 0.0 {
        return Vec::new();
    }
    let at = |py: f32| -> Argb {
        let t = ((py - y) / h).clamp(0.0, 1.0);
        lerp_argb(top, bottom, t)
    };
    let flat = rounded(rect, radius, top);
    let mut out = flat;
    // Re-colour each corner by its height: the fan's rim vertices are the second and third of
    // every triangle, so this is a single pass over them.
    for tri in &mut out {
        tri[1].argb = at(tri[1].pos[1]);
        tri[2].argb = at(tri[2].pos[1]);
    }
    // The fan's centre is the first triangle's first vertex; give it the middle of the ramp.
    if let Some(first) = out.first_mut() {
        first[0].argb = lerp_argb(top, bottom, 0.5);
    }
    out
}

/// A one-pixel rim around `rect`: four thin quads, which is what the canvas can draw exactly.
///
/// The rim is what makes a panel read as glass with an edge instead of a coloured rectangle, so
/// the top edge is brighter than the bottom: light comes from above.
pub fn rim(rect: Rect, lit: Argb, shade: Argb) -> [ (Rect, Argb); 4 ] {
    let [x, y, w, h] = rect;
    [
        ([x, y, w, 1.0], lit),
        ([x, y, 1.0, h], lit),
        ([x, y + h - 1.0, w, 1.0], shade),
        ([x + w - 1.0, y, 1.0, h], shade),
    ]
}

/// A quad as two triangles.
pub fn quad(rect: Rect, top: Argb, bottom: Argb) -> Vec<[GuiVertex; 3]> {
    let [x, y, w, h] = rect;
    if w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }
    let (tl, tr) = (vertex([x, y], top), vertex([x + w, y], top));
    let (bl, br) = (vertex([x, y + h], bottom), vertex([x + w, y + h], bottom));
    vec![[tl, tr, br], [tl, br, bl]]
}

/// One corner vertex.
pub const fn vertex(pos: [f32; 2], argb: Argb) -> GuiVertex {
    GuiVertex { pos, argb }
}

/// Straight-alpha blend from `a` to `b`, with `t` clamped.
pub fn lerp_argb(a: Argb, b: Argb, t: f32) -> Argb {
    let t = t.clamp(0.0, 1.0);
    let ch = |shift: u32| -> u32 {
        // As f32 before the subtraction: `u32 - u32` panics on the first channel that runs
        // downhill, which is most of them, and this is called with a full black for every card.
        let av = ((a >> shift) & 0xFF) as f32;
        let bv = ((b >> shift) & 0xFF) as f32;
        (av + (bv - av) * t).round() as u32
    };
    (ch(24) << 24) | (ch(16) << 16) | (ch(8) << 8) | ch(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANEL: Rect = [40.0, 20.0, 200.0, 120.0];

    #[test]
    fn a_rounded_rect_stays_inside_its_bounds() {
        for tri in rounded(PANEL, PANEL_RADIUS, 0xFF00_0000) {
            for vertex in tri {
                assert!(
                    vertex.pos[0] >= PANEL[0] - 0.01
                        && vertex.pos[0] <= PANEL[0] + PANEL[2] + 0.01,
                    "a vertex escaped the width: {:?}",
                    vertex.pos
                );
                assert!(
                    vertex.pos[1] >= PANEL[1] - 0.01
                        && vertex.pos[1] <= PANEL[1] + PANEL[3] + 0.01,
                    "a vertex escaped the height: {:?}",
                    vertex.pos
                );
            }
        }
    }

    #[test]
    fn a_rounded_rect_is_all_finite() {
        for tri in rounded(PANEL, PANEL_RADIUS, 0xFF12_3456) {
            for vertex in tri {
                assert!(vertex.pos[0].is_finite() && vertex.pos[1].is_finite());
            }
        }
    }

    #[test]
    fn the_corners_are_actually_rounded() {
        // No vertex may sit exactly on a corner of the bounds: that is a square corner, and the
        // whole point of the fan is that they are cut.
        let cut = rounded(PANEL, PANEL_RADIUS, 0xFF00_0000);
        let corners = [
            [PANEL[0], PANEL[1]],
            [PANEL[0] + PANEL[2], PANEL[1]],
            [PANEL[0], PANEL[1] + PANEL[3]],
            [PANEL[0] + PANEL[2], PANEL[1] + PANEL[3]],
        ];
        for tri in &cut {
            for vertex in tri {
                for corner in corners {
                    let dx = (vertex.pos[0] - corner[0]).abs();
                    let dy = (vertex.pos[1] - corner[1]).abs();
                    assert!(
                        dx > 0.01 || dy > 0.01,
                        "vertex {:?} sits on the square corner {:?}",
                        vertex.pos,
                        corner
                    );
                }
            }
        }
    }

    #[test]
    fn a_radius_wider_than_the_card_closes_the_shape() {
        // A card 10 tall with a 20 radius must still be a closed stadium, not an inverted fan.
        let stadium = rounded([0.0, 0.0, 40.0, 10.0], 20.0, 0xFFFF_FFFF);
        assert!(!stadium.is_empty());
        for tri in stadium {
            for vertex in tri {
                assert!(vertex.pos[1] >= -0.01 && vertex.pos[1] <= 10.01);
                assert!(vertex.pos[0] >= -0.01 && vertex.pos[0] <= 40.01);
            }
        }
    }

    #[test]
    fn a_card_too_small_to_round_is_one_quad() {
        let flat = rounded([0.0, 0.0, 40.0, 20.0], 0.0, 0xFF00_0000);
        assert_eq!(flat.len(), 2, "a square card should be two triangles");
    }

    #[test]
    fn an_empty_rect_draws_nothing() {
        assert!(rounded([0.0, 0.0, 0.0, 20.0], 4.0, 0xFFFF_FFFF).is_empty());
        assert!(rounded([0.0, 0.0, 20.0, 0.0], 4.0, 0xFFFF_FFFF).is_empty());
        assert!(rounded_gradient([0.0, 0.0, 20.0, 0.0], 4.0, 0, 0).is_empty());
    }

    #[test]
    fn a_gradient_runs_from_the_top_colour_to_the_bottom() {
        let top = 0xFF_00_00_00;
        let bottom = 0xFF_FF_FF_FF;
        let mesh = rounded_gradient([0.0, 0.0, 100.0, 40.0], 4.0, top, bottom);
        let mut saw_top = false;
        let mut saw_bottom = false;
        for tri in &mesh {
            for vertex in tri {
                if vertex.pos[1] < 1.0 && vertex.argb == top {
                    saw_top = true;
                }
                if vertex.pos[1] > 39.0 && vertex.argb == bottom {
                    saw_bottom = true;
                }
            }
        }
        assert!(saw_top, "no vertex carried the top colour");
        assert!(saw_bottom, "no vertex carried the bottom colour");
    }

    /// The overflow the first CI run caught: `u32 - u32` on a channel that runs downhill.
    #[test]
    fn the_lerp_survives_a_channel_running_downhill() {
        assert_eq!(lerp_argb(0xFF_FF_FF_FF, 0xFF_00_00_00, 0.5), 0xFF_80_80_80);
        assert_eq!(lerp_argb(0xFF_FF_FF_FF, 0xFF_00_00_00, 0.0), 0xFF_FF_FF_FF);
        // The far end goes all the way down to zero without wrapping past it.
        assert_eq!(lerp_argb(0xFF_80_80_80, 0x00_00_00_00, 1.0), 0x00_00_00_00);
    }

    #[test]
    fn the_lerp_is_exact_at_both_ends() {
        let a = 0xFF_10_20_30;
        let b = 0xFF_40_50_60;
        assert_eq!(lerp_argb(a, b, 0.0), a);
        assert_eq!(lerp_argb(a, b, 1.0), b);
        assert_eq!(lerp_argb(a, b, -5.0), a, "t was not clamped low");
        assert_eq!(lerp_argb(a, b, 5.0), b, "t was not clamped high");
    }

    #[test]
    fn the_rim_is_one_pixel_on_every_side() {
        let [top, left, bottom, right] = rim(PANEL, 0xFFFF_FFFF, 0xFF00_0000);
        assert_eq!(top.0[3], 1.0);
        assert_eq!(left.0[2], 1.0);
        assert_eq!(bottom.0[3], 1.0);
        assert_eq!(right.0[2], 1.0);
        // The top edge is lit and the bottom edge is in shade: light from above.
        assert_eq!(top.1, 0xFFFF_FFFF);
        assert_eq!(bottom.1, 0xFF00_0000);
    }

    #[test]
    fn the_ease_never_overshoots() {
        assert_eq!(ease(0.0), 0.0);
        assert_eq!(ease(1.0), 1.0);
        assert_eq!(ease(-3.0), 0.0);
        assert_eq!(ease(9.0), 1.0);
        let mut last = 0.0;
        for step in 0..=20 {
            let value = ease(step as f32 / 20.0);
            assert!(value >= last, "the ease went backwards at {step}");
            last = value;
        }
    }

    #[test]
    fn a_phase_stays_in_range_and_a_zero_period_is_safe() {
        for ms in [0, 1, 250, 999, 1000, 123_456] {
            let p = phase(ms, 1000);
            assert!((0.0..1.0).contains(&p), "phase {p} out of range at {ms}");
        }
        assert_eq!(phase(500, 0), 0.0, "a zero period divided by zero");
    }

    #[test]
    fn a_pulse_rises_then_falls() {
        let low = pulse(0, 1000);
        let high = pulse(500, 1000);
        let back = pulse(1000, 1000);
        assert!(high > low, "the pulse never rose");
        assert!((back - low).abs() < 0.01, "the pulse did not return");
    }

    #[test]
    fn alpha_scaling_keeps_the_colour_and_scales_the_alpha() {
        assert_eq!(alpha_percent(0xFF_12_34_56, 50), 0x7F_12_34_56);
        assert_eq!(alpha_percent(0xFF_12_34_56, 0).alpha(), 0);
        assert_eq!(with_alpha(0xFF_12_34_56, 0x40), 0x40_12_34_56);
    }

    /// A tiny helper so the test above reads: the top byte is the alpha.
    trait Alpha {
        fn alpha(self) -> u32;
    }
    impl Alpha for u32 {
        fn alpha(self) -> u32 {
            (self >> 24) & 0xFF
        }
    }
}

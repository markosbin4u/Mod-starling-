//! Glass, light and motion for the dashboard: the shapes a plain rectangle cannot make.
//!
//! The canvas has no stroke, no rounded rectangle and no blur, but it has two things that get
//! there: `fill_gradient` for a surface that catches light, and a one-pixel rim for an edge that
//! reads. An earlier version built rounded corners out of `triangles`; the canvas blended that fan
//! into spikes across the panel on the phone, so surfaces are gradient fills now and the bevel is
//! a lit top edge and a shaded bottom edge. Everything here is plain data, so a test can check the
//! clamps, the gradient ends and the animation range with no game to draw in.
//!
//! Glass is not transparency for its own sake. Over a busy world a flat 30% black panel makes
//! text hard to read, so the panel here is layered: a faint lit top, a dark body, and a bright
//! one-pixel rim that reads as a bevel. That is what makes it look like a surface with an edge
//! rather than a translucent hole.

/// A straight-alpha ARGB colour.
pub type Argb = u32;
/// A rectangle in GUI pixels.
pub type Rect = [f32; 4];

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

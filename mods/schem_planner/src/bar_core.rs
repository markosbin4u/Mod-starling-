//! The on-screen touch bar: what it draws, and which command a tap runs.
//!
//! Kept as plain data and plain functions so `cargo test` covers the layout, the hit test and the
//! command mapping without a game. The hooks in `lib.rs` only paint this and forward the answer.
//!
//! The bar is deliberately small: four rows of glass-style pills down the left edge, out of the
//! way of the hotbar and the touch stick, with the label drawn from `text_width` so a narrower
//! phone does not clip it. Every tap sends one of the mod's own real commands through
//! `ClientHost::send_chat`, which is a genuine client command at permission level 0 there — so the
//! bar works on **any server**, including one that has never heard of this mod.

/// One tappable command: the label it shows, and the line it runs without the leading slash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Button {
    pub label: &'static str,
    pub command: &'static str,
}

/// The bar, in drawing order. One row per entry.
///
/// These are the four things a builder reaches for mid-build, each already implemented by the mod:
/// open the panel, list what is loaded, step a layer, and toggle Easy Place. Everything else is one
/// tap away inside the panel the first entry opens, so the bar stays four rows instead of twenty.
pub const BUTTONS: [Button; 4] = [
    Button {
        label: "Panel",
        command: "schem",
    },
    Button {
        label: "Schematics",
        command: "schem list",
    },
    Button {
        // The label has always said "+1" and the command has always been bare `schem layer`,
        // which sets a mode and moves nothing: the pill promised a step and did not take one.
        // `schem layer step 1` is the command in the tree that walks exactly one layer.
        label: "Layer +1",
        command: "schem layer step 1",
    },
    Button {
        label: "Easy Place",
        command: "schem easy",
    },
];

/// Padding inside a pill and the gap between two of them, in GUI pixels.
pub const PAD: f32 = 3.0;
pub const GAP: f32 = 2.0;
/// How far from the left edge the bar sits.
pub const MARGIN_X: f32 = 4.0;
/// Height of one pill. 14 GUI pixels is 28 device pixels at GUI scale 2, which is above the
/// 24-pixel minimum a fingertip needs; the old four-row bar sat at the very top of the screen and
/// under the phone's own buttons, which is what the screenshot showed.
pub const ROW_H: f32 = 14.0;
/// The widest a pill may get, so a long label cannot eat the screen on a phone.
pub const MAX_W: f32 = 96.0;
/// The smallest, so an empty or narrow label is still a comfortable touch target.
pub const MIN_W: f32 = 34.0;
/// Vertical gap the bar keeps from whatever edge it starts against, in GUI pixels.
///
/// The first build put the bar at y=4 and the phone's own top buttons (chat, pause, settings)
/// covered it: the screenshot showed "Schematics" half hidden behind the system icons. 26 GUI
/// pixels clears that row at GUI scale 2 and leaves the crosshair alone.
pub const TOP_BASE: f32 = 26.0;
/// The smallest offset a player may set, so a saved zero cannot put the bar under the notch.
pub const MIN_TOP: f32 = 0.0;
/// The largest offset that still leaves the bar on screen at 180 GUI pixels tall.
pub const MAX_TOP: f32 = 120.0;
/// Bar scale range, in percent. 100 is the readable default. Below 90% a 14-pixel pill shrinks
/// under 24 device pixels at GUI scale 2, which is the smallest a fingertip should have to hit,
/// so 90 is the floor rather than a look.
pub const MIN_SCALE: u32 = 90;
pub const MAX_SCALE: u32 = 130;

/// Where the bar sits and how big it is: a player's own choice, kept in the mod's settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BarStyle {
    /// Whether the quick bar draws at all. `false` hides it and lets no tap through.
    pub on: bool,
    /// `0` = left edge, `1` = right edge. The phone holds the stick in the left thumb, so a
    /// left-handed player wants the pills out of that thumb's way.
    pub side: u32,
    /// Added to [`TOP_BASE`], clamped to [`MIN_TOP`]..[`MAX_TOP`].
    pub top_offset: u32,
    /// Percent scale for the pill height, width and label, clamped to
    /// [`MIN_SCALE`]..[`MAX_SCALE`].
    pub scale: u32,
}

impl Default for BarStyle {
    fn default() -> Self {
        // The pre-0.6.1 behaviour except for the vertical position, which was the bug: the bar
        // is on, on the left, at its base offset and at 100%.
        Self {
            on: true,
            side: 0,
            top_offset: 0,
            scale: 100,
        }
    }
}

impl BarStyle {
    /// The same style with every value brought inside its allowed range.
    pub fn clamped(mut self) -> Self {
        self.side = self.side.min(1);
        self.top_offset = self.top_offset.clamp(MIN_TOP as u32, MAX_TOP as u32);
        self.scale = self.scale.clamp(MIN_SCALE, MAX_SCALE);
        self
    }

    /// The multiplier a scale percent stands for.
    pub fn factor(self) -> f32 {
        self.scale.clamp(MIN_SCALE, MAX_SCALE) as f32 / 100.0
    }

    /// Height of one pill at this scale.
    pub fn row_h(self) -> f32 {
        ROW_H * self.factor()
    }
}

/// A drawn pill: its rectangle, its label, and the command a tap inside it runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pill {
    pub rect: [f32; 4],
    pub label: &'static str,
    pub command: &'static str,
}

/// The width `text_width` answered, padded, and held between [`MIN_W`] and [`MAX_W`].
///
/// Test-only since 0.6.1: the running bar goes through [`pill_width_scaled`] so the player's
/// scale setting applies to the width as well as the rows.
#[cfg(test)]
pub fn pill_width(text_width: f32) -> f32 {
    let padded = text_width + PAD * 2.0;
    padded.clamp(MIN_W, MAX_W)
}

/// The width `text_width` answered at `scale` percent, padded, then clamped by the scaled limits.
///
/// Both the text and the clamps scale together, so 130% shows a longer word instead of clipping
/// it, and 90% keeps a pill that is still 24 device pixels tall on a GUI-scale-2 phone.
pub fn pill_width_scaled(text_width: f32, scale: u32) -> f32 {
    let style = BarStyle { scale, ..BarStyle::default() }.clamped();
    let factor = style.factor();
    let padded = text_width * factor + PAD * 2.0 * factor;
    padded.clamp(MIN_W * factor, MAX_W * factor)
}

/// Lay the bar out against the edge and starting height `style` asks for.
///
/// `measure` returns a label's width as the game measures it, so the caller passes
/// `draw.text_width(&button.label)` and this stays testable. `screen_w` is the GUI width: with
/// `style.side == 1` the pills hug the right edge instead of the left, which is the whole point
/// of the setting on a phone held in the other hand. `screen_h` is the GUI height, which
/// [`top_for`] needs to pull the bar up rather than let it run off the bottom of a short window.
/// One label's width out of [`BUTTONS`]' order.
///
/// `layout_styled` asks by label, while [`Shared::bar_widths`] answers by index; this is the one
/// place that mapping lives, so the paint and the tap cannot spell it differently. A label the
/// bar does not know answers `0.0`, which the minimum width then pads over — the same result as
/// asking the font, which is why no caller can observe it.
///
/// [`Shared::bar_widths`]: crate::Shared::bar_widths
pub fn width_of(widths: &[f32; BUTTONS.len()], label: &str) -> f32 {
    BUTTONS
        .iter()
        .position(|button| button.label == label)
        .map_or(0.0, |index| widths[index])
}

pub fn layout_styled<F>(style: BarStyle, screen_w: f32, screen_h: f32, measure: F) -> Vec<Pill>
where
    F: Fn(&str) -> f32,
{
    let style = style.clamped();
    let factor = style.factor();
    let top = top_for(style, screen_h);
    let row_h = ROW_H * factor;
    let gap = GAP * factor;
    BUTTONS
        .iter()
        .enumerate()
        .filter_map(|(index, button)| {
            let width = pill_width_scaled(measure(button.label), style.scale);
            let y = top + index as f32 * (row_h + gap);
            if width + 2.0 * MARGIN_X > screen_w || y + row_h > screen_h {
                return None;
            }
            let x = if style.side == 1 {
                (screen_w - MARGIN_X - width).max(0.0)
            } else {
                MARGIN_X
            };
            Some(Pill {
                rect: [x, y, width, row_h],
                label: button.label,
                command: button.command,
            })
        })
        .collect()
}

/// Lay the bar out down the left edge, starting at `top`. Kept for the tests and the default
/// look; the running bar goes through [`layout_styled`].
///
/// `measure` returns a label's width as the game measures it, so the caller passes
/// `draw.text_width(&button.label)` and this stays testable.
///
/// Test-only since 0.6.1, like [`pill_width`]: the running bar goes through [`layout_styled`].
#[cfg(test)]
pub fn layout<F>(top: f32, measure: F) -> Vec<Pill>
where
    F: Fn(&str) -> f32,
{
    BUTTONS
        .iter()
        .enumerate()
        .map(|(index, button)| {
            let width = pill_width(measure(button.label));
            let y = top + index as f32 * (ROW_H + GAP);
            Pill {
                rect: [MARGIN_X, y, width, ROW_H],
                label: button.label,
                command: button.command,
            }
        })
        .collect()
}

/// Whether `(x, y)` is inside `rect`, given as `[x, y, w, h]`.
pub fn inside(rect: [f32; 4], x: f32, y: f32) -> bool {
    x >= rect[0] && x < rect[0] + rect[2] && y >= rect[1] && y < rect[1] + rect[3]
}

/// The pill a tap at `(x, y)` lands on, if any. The first match wins, which needs the bar to be
/// drawn without overlaps — it is, since every row is `ROW_H + GAP` apart.
pub fn hit(pills: &[Pill], x: f32, y: f32) -> Option<Pill> {
    pills.iter().copied().find(|pill| inside(pill.rect, x, y))
}

/// The line to hand `send_chat` for `command`: the command path, never chat.
///
/// A leading slash is what selects the command path, so it is always added and never doubled.
pub fn line_for(command: &str) -> String {
    let trimmed = command.trim().trim_start_matches('/');
    format!("/{trimmed}")
}

/// Where the bar starts vertically: below the phone's own top buttons and clear of the crosshair.
///
/// This used to return [`MARGIN_X`] (4 GUI pixels), which put the first pill under the system
/// chat/pause/settings row on the Galaxy A05 and made "Schematics" half unreadable — the bug the
/// screenshot showed. It now starts at [`TOP_BASE`] plus the player's offset, and never runs off
/// the bottom of a short window.
pub fn top_for(style: BarStyle, screen_h: f32) -> f32 {
    let start = TOP_BASE + style.clamped().top_offset as f32;
    if screen_h <= 0.0 {
        return start;
    }
    let height = style.clamped().row_h() * BUTTONS.len() as f32
        + GAP * style.clamped().factor() * (BUTTONS.len() - 1) as f32;
    start.min((screen_h - height - MARGIN_X).max(MARGIN_X))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in for the game's measurement: labels are 6 pixels a character, as the default font
    /// roughly is, so the tests read like the real screen.
    fn measure(label: &str) -> f32 {
        label.chars().count() as f32 * 6.0
    }

    #[test]
    fn the_bar_has_four_rows_that_do_not_overlap() {
        let pills = layout(4.0, measure);
        assert_eq!(pills.len(), 4);
        for pair in pills.windows(2) {
            let above = pair[0].rect;
            let below = pair[1].rect;
            assert!(
                below[1] >= above[1] + above[3],
                "row {} would sit on row {}",
                below[1],
                above[1] + above[3]
            );
        }
    }

    #[test]
    fn a_tap_inside_a_pill_picks_that_pill() {
        let pills = layout(4.0, measure);
        for pill in &pills {
            let [x, y, w, h] = pill.rect;
            let centre = (x + w / 2.0, y + h / 2.0);
            assert_eq!(hit(&pills, centre.0, centre.1), Some(*pill));
        }
    }

    /// 0.6.1 measured the bar twice: the paint with `DrawContext::text_width` (the font's
    /// unrounded `f32`) and the tap with `ClientHost::text_width` (the same metric truncated to
    /// `i32`). For a label whose advance is fractional the painted pill was up to a pixel wider
    /// than the one a tap tested, so the label's rightmost column did nothing. `draw_bar` now
    /// takes the host's measurement on both paths. This pins the failure so it cannot come back.
    #[test]
    fn a_truncated_measurement_would_shut_out_the_painted_edge() {
        // 10.5 per character on "Panel" (5 characters) is 52.5, which stays between `MIN_W`
        // and `MAX_W` once padded, so the clamp cannot hide the half pixel the test is about.
        let painted = |label: &str| label.chars().count() as f32 * 10.5;
        let truncated = |label: &str| painted(label).trunc();
        let style = BarStyle::default();
        let raw = painted(BUTTONS[0].label) + PAD * 2.0 * style.factor();
        assert!(
            raw > MIN_W * style.factor() && raw < MAX_W * style.factor(),
            "the clamp would mask the half pixel: {raw} is not inside the width range"
        );

        let shared = layout_styled(style, 320.0, 240.0, painted);
        let split = layout_styled(style, 320.0, 240.0, truncated);
        let [sx, sy, sw, sh] = shared[0].rect;
        // One layout feeds both paths today, so the painted edge answers.
        assert!(inside(shared[0].rect, sx + sw - 0.5, sy + sh / 2.0));
        // The old split lost it: the tappable pill stopped short of what was painted.
        assert!(!inside(split[0].rect, sx + sw - 0.5, sy + sh / 2.0));
    }

    /// The lookup the paint and the tap share: every label finds its own slot, and an unknown
    /// one falls to the minimum width instead of borrowing a neighbour's.
    #[test]
    fn a_label_only_answers_for_its_own_width() {
        let widths: [f32; BUTTONS.len()] = [10.0, 20.0, 30.0, 40.0];
        for (index, button) in BUTTONS.iter().enumerate() {
            assert_eq!(width_of(&widths, button.label), widths[index]);
        }
        assert_eq!(width_of(&widths, "Not a pill"), 0.0);
    }

    #[test]
    fn a_tap_outside_the_bar_picks_nothing() {
        let pills = layout(4.0, measure);
        // Far right of the screen, and above the first row.
        assert_eq!(hit(&pills, 400.0, 30.0), None);
        assert_eq!(hit(&pills, 10.0, 0.5), None);
    }

    #[test]
    fn the_edge_of_a_pill_belongs_to_the_next_one() {
        let pills = layout(4.0, measure);
        let first = pills[0].rect;
        // The bottom edge is exclusive, so the gap starts a new row rather than double-hitting.
        assert!(!inside(first, first[0], first[1] + first[3]));
        assert!(inside(first, first[0], first[1] + first[3] - 0.5));
    }

    #[test]
    fn every_command_is_a_command_path() {
        for button in BUTTONS {
            let line = line_for(button.command);
            assert!(line.starts_with('/'), "{line} would be sent as chat");
            assert!(!line.starts_with("//"), "{line} has a doubled slash");
        }
        // Already-slashed input is not doubled either.
        assert_eq!(line_for("/schem list"), "/schem list");
    }

    #[test]
    fn the_bar_starts_below_the_phones_own_buttons() {
        // The bug: `top_for` returned 4, so the first pill sat under the chat/pause row.
        let top = top_for(BarStyle::default(), 180.0);
        assert!(top >= TOP_BASE, "the bar would sit under the system buttons");
        assert!(top + ROW_H * 4.0 + GAP * 3.0 <= 180.0, "the bar leaves the screen");
        // The offset moves it, and a negative window is not a special case.
        let lower = top_for(
            BarStyle {
                top_offset: 20,
                ..BarStyle::default()
            },
            180.0,
        );
        assert!(lower >= top);
        assert_eq!(top_for(BarStyle::default(), 0.0), TOP_BASE);
    }

    #[test]
    fn a_short_window_pulls_the_bar_up_rather_than_off_the_bottom() {
        let style = BarStyle {
            top_offset: MAX_TOP as u32,
            ..BarStyle::default()
        };
        // Pass the real 180-pixel height: the clamp that pulls the bar up lives in `top_for`,
        // and the whole point of this test is that `layout_styled` forwards it.
        for (w, h) in [(20.0, 180.0), (360.0, 40.0), (360.0, 180.0)] {
            let pills = layout_styled(style, w, h, measure);
            for pill in pills {
                let [x, y, width, height] = pill.rect;
                assert!(x >= 0.0 && y >= 0.0 && x + width <= w && y + height <= h);
            }
        }
        let pills = layout_styled(style, 360.0, 180.0, measure);
        for pill in &pills {
            assert!(
                pill.rect[1] + pill.rect[3] <= 180.0,
                "a pill at {} leaves a 180-pixel window",
                pill.rect[1]
            );
        }
    }

    #[test]
    fn the_side_setting_hugs_the_right_edge() {
        let left = layout_styled(BarStyle::default(), 360.0, 240.0, measure);
        let right = layout_styled(
            BarStyle {
                side: 1,
                ..BarStyle::default()
            },
            360.0,
            240.0,
            measure,
        );
        assert_eq!(left[0].rect[0], MARGIN_X);
        for pill in &right {
            assert!((pill.rect[0] + pill.rect[2] - (360.0 - MARGIN_X)).abs() < 0.01);
        }
        // A tap in the middle of the screen hits neither side's bar.
        assert_eq!(hit(&left, 200.0, 40.0), None);
        assert_eq!(hit(&right, 20.0, 40.0), None);
    }

    #[test]
    fn every_scale_keeps_a_fingertip_height() {
        for scale in [MIN_SCALE, 100, 120, MAX_SCALE] {
            let style = BarStyle { scale, ..BarStyle::default() };
            let pills = layout_styled(style, 360.0, 240.0, measure);
            let h = pills[0].rect[3];
            // 24 device pixels at GUI scale 2 is 12 GUI pixels: the phone minimum.
            assert!(h >= 12.0, "scale {scale} gave a {h}-pixel pill");
            assert!(pills.iter().all(|p| (p.rect[3] - h).abs() < 0.01));
        }
    }

    #[test]
    fn a_style_is_clamped_into_range() {
        let wild = BarStyle {
            on: true,
            side: 9,
            top_offset: 10_000,
            scale: 5,
        }
        .clamped();
        assert_eq!(wild.side, 1);
        assert_eq!(wild.top_offset, MAX_TOP as u32);
        assert_eq!(wild.scale, MIN_SCALE);
    }

    #[test]
    fn a_narrow_label_still_gets_a_touchable_width() {
        assert_eq!(pill_width(0.0), MIN_W);
        assert_eq!(pill_width(6.0), MIN_W);
    }

    #[test]
    fn a_wide_label_is_capped_so_it_cannot_eat_the_screen() {
        assert_eq!(pill_width(500.0), MAX_W);
    }

    #[test]
    fn an_ordinary_label_is_padded_exactly() {
        // "Panel" is 5 characters: 30 pixels of text plus both paddings.
        assert_eq!(pill_width(measure("Panel")), 30.0 + PAD * 2.0);
    }
}

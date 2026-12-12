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
/// Height of one pill.
pub const ROW_H: f32 = 14.0;
/// The widest a pill may get, so a long label cannot eat the screen on a phone.
pub const MAX_W: f32 = 96.0;
/// The smallest, so an empty or narrow label is still a comfortable touch target.
pub const MIN_W: f32 = 34.0;

/// A drawn pill: its rectangle, its label, and the command a tap inside it runs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pill {
    pub rect: [f32; 4],
    pub label: &'static str,
    pub command: &'static str,
}

/// The width `text_width` answered, padded, and held between [`MIN_W`] and [`MAX_W`].
pub fn pill_width(text_width: f32) -> f32 {
    let padded = text_width + PAD * 2.0;
    padded.clamp(MIN_W, MAX_W)
}

/// Lay the bar out down the left edge, starting at `top`.
///
/// `measure` returns a label's width as the game measures it, so the caller passes
/// `draw.text_width(&button.label)` and this stays testable.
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

/// Where the bar starts vertically: just under the top edge, below nothing but the very top of
/// the screen, keeping clear of the crosshair in the middle.
pub fn top_for(screen_h: f32) -> f32 {
    let _ = screen_h;
    MARGIN_X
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

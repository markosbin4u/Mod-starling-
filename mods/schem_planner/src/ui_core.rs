//! The dashboard screen's shape: what it shows, where each button sits, and what a press runs.
//!
//! Plain data and plain functions, so `cargo test` covers the layout and the command mapping
//! without a game. `lib.rs` only mounts these as real widgets.
//!
//! The screen is a grid of full-width rows, three columns of nothing, so a phone held in either
//! hand reaches every button: the GUI is drawn at the screen's own scale, and a row is 26 pixels
//! high, which is roughly a fingertip at scale 2. Content is centred on the screen's width, and a
//! row never gets wider than [`MAX_ROW_W`] so a tablet does not stretch a button across half a
//! metre of glass.

/// The screen's title key.
pub const TITLE_KEY: &str = "schem_planner.ui.title";

/// One row of the dashboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// Translation key for the label.
    pub label: &'static str,
    /// The command this row runs, without the leading slash. Empty for a row that only reports a
    /// value and runs nothing.
    pub command: &'static str,
}

/// Every row, top to bottom.
///
/// These are the jobs a builder opens this screen for, in the order they reach for them: get a
/// schematic in, see what is loaded, adjust the ghost, then the two behaviours that place blocks.
/// Anything not here is one tap away through the panel row, which prints the full command list.
pub const ROWS: [Row; 8] = [
    Row {
        label: "schem_planner.ui.load",
        command: "schemlocal",
    },
    Row {
        label: "schem_planner.ui.schematics",
        command: "schem list",
    },
    Row {
        label: "schem_planner.ui.layer_up",
        command: "schem layer",
    },
    Row {
        label: "schem_planner.ui.layer_down",
        command: "schem layer down",
    },
    Row {
        label: "schem_planner.ui.rotate",
        command: "schem rotate",
    },
    Row {
        label: "schem_planner.ui.mirror",
        command: "schem mirror",
    },
    Row {
        label: "schem_planner.ui.easy_place",
        command: "schem easy",
    },
    Row {
        label: "schem_planner.ui.auto_place",
        command: "schem auto",
    },
];

/// Height of one row, and the gap under it, in GUI pixels.
pub const ROW_H: f32 = 24.0;
pub const ROW_GAP: f32 = 4.0;
/// The widest a row may get, so a tablet does not stretch one button across the world.
pub const MAX_ROW_W: f32 = 300.0;
/// The narrowest, so a phone in portrait still has a comfortable target.
pub const MIN_ROW_W: f32 = 140.0;
/// Space kept at the top of the screen for the title, and at the bottom for Done.
pub const HEADER_H: f32 = 34.0;
pub const FOOTER_H: f32 = 30.0;

/// One mounted button: its rectangle and the row it came from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub rect: [f32; 4],
    pub row: Row,
}

/// Where the first row starts: under the header, which leaves room for the screen's own title.
pub fn first_row_y() -> f32 {
    HEADER_H
}

/// The row's width for a screen `screen_w` wide: the smaller of the cap and what is left after
/// the side margins, and never under the minimum.
pub fn row_width(screen_w: f32) -> f32 {
    let available = screen_w - 16.0;
    available.clamp(MIN_ROW_W, MAX_ROW_W)
}

/// Lay every row out, centred, one under the other.
pub fn layout(screen_w: f32) -> Vec<Placed> {
    let width = row_width(screen_w);
    let left = ((screen_w - width) / 2.0).floor().max(8.0);
    ROWS.iter()
        .enumerate()
        .map(|(index, row)| Placed {
            rect: [
                left,
                first_row_y() + index as f32 * (ROW_H + ROW_GAP),
                width,
                ROW_H,
            ],
            row: *row,
        })
        .collect()
}

/// The total height every row needs, footer included: what a screen must offer to show them all
/// without scrolling. The screen mounts every row regardless, so this is a guard for tests and for
/// a future scrolled layout rather than a clip.
pub fn content_height() -> f32 {
    HEADER_H + ROWS.len() as f32 * (ROW_H + ROW_GAP) + FOOTER_H
}

/// The rectangle for a Done button, centred under the last row, given the screen's size.
pub fn done_rect(screen_w: f32, screen_h: f32) -> [f32; 4] {
    let width = 100.0_f32.min(row_width(screen_w));
    let y = (screen_h - FOOTER_H).max(first_row_y());
    [((screen_w - width) / 2.0).floor().max(8.0), y, width, 20.0]
}

/// The line a row's press sends, or `None` for a row that runs nothing.
///
/// A leading slash is what selects the command path, so it is always added and never doubled.
pub fn line_for(row: Row) -> Option<String> {
    if row.command.is_empty() {
        return None;
    }
    let trimmed = row.command.trim().trim_start_matches('/');
    Some(format!("/{trimmed}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rows_do_not_overlap_and_are_centred() {
        let placed = layout(360.0);
        assert_eq!(placed.len(), ROWS.len());
        for pair in placed.windows(2) {
            let above = pair[0].rect;
            let below = pair[1].rect;
            assert!(below[1] >= above[1] + above[3], "rows would overlap");
            assert_eq!(above[0], below[0], "rows would not line up");
        }
        let first = placed[0].rect;
        let left_margin = first[0];
        let right_margin = 360.0 - (first[0] + first[2]);
        assert!((left_margin - right_margin).abs() < 1.5, "not centred");
    }

    #[test]
    fn a_phone_width_gets_a_readable_button() {
        // A small phone at GUI scale 2 is about 180 wide.
        let placed = layout(180.0);
        assert!(placed[0].rect[2] >= MIN_ROW_W);
        assert!(placed[0].rect[2] <= 180.0 - 16.0);
    }

    #[test]
    fn a_tablet_does_not_stretch_the_row() {
        assert_eq!(row_width(1200.0), MAX_ROW_W);
    }

    #[test]
    fn every_row_fits_before_the_footer_on_a_sideways_phone() {
        // A 640x360 phone held sideways: the seven-row content must end above the Done button.
        let placed = layout(640.0);
        let last = placed.last().unwrap().rect;
        let done = done_rect(640.0, 360.0);
        assert!(
            last[1] + last[3] <= done[1],
            "the last row would sit under Done: {} > {}",
            last[1] + last[3],
            done[1]
        );
    }

    #[test]
    fn the_content_height_matches_the_rows() {
        let placed = layout(360.0);
        let last = placed.last().unwrap().rect;
        assert!(last[1] + last[3] + ROW_GAP <= content_height());
    }

    #[test]
    fn every_row_that_has_a_command_sends_a_command_path() {
        for row in ROWS {
            match line_for(row) {
                Some(line) => {
                    assert!(line.starts_with('/'), "{line} would be sent as chat");
                    assert!(!line.starts_with("//"), "{line} has a doubled slash");
                }
                None => assert!(row.command.is_empty()),
            }
        }
    }

    #[test]
    fn an_empty_command_runs_nothing() {
        let silent = Row {
            label: "x",
            command: "",
        };
        assert_eq!(line_for(silent), None);
    }

    #[test]
    fn no_two_rows_run_the_same_command() {
        let mut seen = Vec::new();
        for row in ROWS {
            assert!(
                !seen.contains(&row.command),
                "two rows would run {}",
                row.command
            );
            seen.push(row.command);
        }
    }
}

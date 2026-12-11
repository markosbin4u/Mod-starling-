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
pub const ROW_H: f32 = 22.0;
pub const ROW_GAP: f32 = 4.0;
/// The widest a button may get, so a tablet does not stretch one across the world.
pub const MAX_ROW_W: f32 = 220.0;
/// The narrowest that still holds a translated label at GUI scale 2.
pub const MIN_ROW_W: f32 = 76.0;
/// Space kept at the top of the screen for the title, and at the bottom for Done.
pub const HEADER_H: f32 = 26.0;
pub const FOOTER_H: f32 = 28.0;
/// The gap between the two columns.
pub const COL_GAP: f32 = 6.0;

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

/// The row's width for a screen `screen_w` wide: fit the two columns and their gap in the space
/// left after the side margins, then hold that between the readable minimum and the cap.
pub fn row_width(screen_w: f32) -> f32 {
    let available = screen_w - 16.0 - COL_GAP;
    (available / 2.0).clamp(MIN_ROW_W, MAX_ROW_W)
}

/// How many rows sit side by side. Two, because a phone held sideways has width to spare and no
/// height: eight rows in one column do not fit, four rows in two do.
pub const COLUMNS: usize = 2;

/// Lay every row out in two columns, the whole block centred.
pub fn layout(screen_w: f32) -> Vec<Placed> {
    let width = row_width(screen_w);
    let block_w = width * COLUMNS as f32 + COL_GAP * (COLUMNS - 1) as f32;
    let left = ((screen_w - block_w) / 2.0).floor().max(8.0);
    ROWS.iter()
        .enumerate()
        .map(|(index, row)| {
            let column = index % COLUMNS;
            let line = index / COLUMNS;
            Placed {
                rect: [
                    left + column as f32 * (width + COL_GAP),
                    first_row_y() + line as f32 * (ROW_H + ROW_GAP),
                    width,
                    ROW_H,
                ],
                row: *row,
            }
        })
        .collect()
}

/// The number of lines the grid needs at this width.
pub fn lines() -> usize {
    ROWS.len().div_ceil(COLUMNS)
}

/// The total height every row needs, footer included: what a screen must offer to show them all
/// without scrolling. The screen mounts every row regardless, so this is a guard for tests and for
/// a future scrolled layout rather than a clip.
pub fn content_height() -> f32 {
    HEADER_H + lines() as f32 * (ROW_H + ROW_GAP) + FOOTER_H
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
    fn the_grid_is_two_columns_of_four() {
        let placed = layout(360.0);
        assert_eq!(placed.len(), ROWS.len());
        assert_eq!(lines(), 4);
        // The first two entries are the top line, side by side at the same height.
        assert_eq!(placed[0].rect[1], placed[1].rect[1]);
        assert_ne!(placed[0].rect[0], placed[1].rect[0]);
        // The third drops to the next line.
        assert!(placed[2].rect[1] > placed[0].rect[1]);
    }

    #[test]
    fn rows_never_overlap_in_either_direction() {
        let placed = layout(360.0);
        for (index, a) in placed.iter().enumerate() {
            for b in placed.iter().skip(index + 1) {
                let [ax, ay, aw, ah] = a.rect;
                let [bx, by, bw, bh] = b.rect;
                let apart = ax + aw <= bx || bx + bw <= ax || ay + ah <= by || by + bh <= ay;
                assert!(apart, "{:?} overlaps {:?}", a.rect, b.rect);
            }
        }
    }

    #[test]
    fn the_block_is_centred() {
        let placed = layout(360.0);
        let left = placed[0].rect[0];
        let right = placed[1].rect[0] + placed[1].rect[2];
        assert!(((360.0 - right) - left).abs() < 1.5, "not centred");
    }

    #[test]
    fn a_phone_width_gets_a_readable_button() {
        let placed = layout(180.0);
        assert!(placed[0].rect[2] >= MIN_ROW_W);
        assert!(placed[1].rect[0] + placed[1].rect[2] <= 180.0);
    }

    #[test]
    fn a_tablet_does_not_stretch_the_row() {
        assert_eq!(row_width(1200.0), MAX_ROW_W);
    }

    #[test]
    fn every_row_fits_before_done_on_a_sideways_phone() {
        // A 640x360 phone held sideways.
        let placed = layout(640.0);
        let lowest = placed
            .iter()
            .map(|p| p.rect[1] + p.rect[3])
            .fold(0.0_f32, f32::max);
        let done = done_rect(640.0, 360.0);
        assert!(lowest <= done[1], "a row would sit under Done: {lowest} > {}", done[1]);
    }

    #[test]
    fn the_content_height_covers_the_grid_and_done() {
        assert!(content_height() <= 180.0, "the grid would not fit a short screen");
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
        assert_eq!(
            line_for(Row {
                label: "x",
                command: ""
            }),
            None
        );
    }

    #[test]
    fn no_two_rows_run_the_same_command() {
        let mut seen = Vec::new();
        for row in ROWS {
            assert!(!seen.contains(&row.command), "two rows run {}", row.command);
            seen.push(row.command);
        }
    }

    #[test]
    fn the_title_key_is_the_screens_own() {
        assert_eq!(TITLE_KEY, "schem_planner.ui.title");
    }
}

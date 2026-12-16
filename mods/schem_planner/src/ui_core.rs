//! The dashboard's rows: what it offers, what each runs, and the line a press sends.
//!
//! Plain data and plain functions, so `cargo test` covers the command mapping and the labels
//! without a game. `ui_paint` turns these into geometry and pixels.
//!
//! Every command here was read out of `commands.rs`, where the command tree is registered. A
//! command that is not in that tree is a row that does nothing but print an error, which is
//! exactly what `schem layer down` did: `schem layer` takes an optional *mode*, so `down` was
//! read as a layer mode and refused with "Unknown layer mode 'down'". The tree's own way to walk
//! one layer is `schem layer step <delta>`, and that is what the arrows run now.

/// The screen's title key, and the two lines the header shows.
pub const TITLE_KEY: &str = "schem_planner.ui.title";
/// One row of the dashboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    /// Translation key for the label.
    pub label: &'static str,
    /// The command this row runs, without the leading slash. Empty for a row that only reports
    /// a value and runs nothing.
    pub command: &'static str,
    /// A mod screen this row opens instead of sending `command`, if it has one.
    ///
    /// The dashboard is the list of jobs, and a job that has its own screen should open it: a
    /// builder tapping **Materials** wants the icons, and sending `/schem materials` printed a
    /// wall of chat over the panel the screen had just closed. A row with a screen keeps its
    /// `command` as the fallback for anything that cannot open one — the chat buttons still use
    /// it — so the two paths never disagree about what the row means.
    pub screen: Option<&'static str>,
    /// The item id whose icon names the row at a glance: a compass for placing, a brick for
    /// layers, a book for materials. This is the one thing the competing GUI does that is worth
    /// copying — a phone user picks a row by its picture before reading a word.
    ///
    /// Part of `Eq` on purpose: `apply_labels` finds a card's translated text by matching the
    /// whole row, so this field can never be left out of a lookup.
    pub icon: &'static str,
}

/// The row that opens the schematic picker, then loads, then adjusts the ghost, then places.
///
/// These are the jobs a builder opens this screen for, in the order they reach for them. Every
/// command is a line from `commands.rs`; nothing here is invented.
pub const ROWS: [Row; 24] = [
    Row {
        label: "schem_planner.ui.load",
        icon: "minecraft:chest",
        // Lists the files in `config/schematics` as tappable buttons, client-side, so this works
        // on a server that does not run the mod at all.
        command: "schemlocal",
        // The picker screen, not the chat list: tapping Load used to print a wall of file buttons
        // over the panel it had just closed. The command stays as the fallback for anything that
        // cannot open a screen, and that is also what a row tap sends on a server with no mod.
        screen: Some(crate::ui_files_screen::SCREEN_ID),
    },
    Row {
        label: "schem_planner.ui.loaded",
        icon: "minecraft:bookshelf",
        command: "schem list",
        screen: None,
    },
    Row {
        label: "schem_planner.ui.layer_up",
        icon: "minecraft:ladder",
        // `schem layer step` takes a delta and re-anchors, and `All` becomes the single layer
        // the player is standing on: one tap is one layer up, as the arrow promises.
        command: "schem layer step 1",
        screen: None,
    },
    Row {
        label: "schem_planner.ui.layer_down",
        icon: "minecraft:scaffolding",
        command: "schem layer step -1",
        screen: None,
    },
    Row {
        label: "schem_planner.ui.rotate",
        icon: "minecraft:compass",
        command: "schem rotate",
        screen: None,
    },
    Row {
        label: "schem_planner.ui.mirror",
        icon: "minecraft:glass_pane",
        command: "schem mirror",
        screen: None,
    },
    Row {
        label: "schem_planner.ui.easy_place",
        icon: "minecraft:scaffolding",
        command: "schem easy",
        screen: None,
    },
    Row {
        label: "schem_planner.ui.auto_place",
        icon: "minecraft:observer",
        command: "schem auto",
        screen: None,
    },
    // The next four are the ones the session already knows how to do but the screen did not
    // offer: move the ghost, see what it needs, and get the files out.
    Row {
        label: "schem_planner.ui.move_here",
        icon: "minecraft:ender_pearl",
        command: "schem origin here",
        screen: None,
    },
    Row {
        label: "schem_planner.ui.drop_to_ground",
        icon: "minecraft:anvil",
        command: "schem origin ground",
        screen: None,
    },
    Row {
        label: "schem_planner.ui.materials",
        icon: "minecraft:bricks",
        command: "schem materials",
        // The icon list, not the chat dump: this is the screen the row is named after.
        screen: Some(crate::ui_materials_screen::SCREEN_ID),
    },
    // The one tap a phone user wants after tuning the ghost: keep the look. It replaced
    // "All layers", which is still one command away and is the least-used card at phone size.
    Row {
        label: "schem_planner.ui.holo_save",
        icon: "minecraft:writable_book",
        command: "schem holo save",
        screen: None,
    },
    // The other direction of Load: what you built by hand becomes a schematic, with two taps of
    // a stick and no typing. `schem create` is a real command (see `commands.rs`), so the chat
    // button and the card run the same thing, and the command is what a player on a server with an
    // older package can still type.
    Row {
        label: "schem_planner.ui.create",
        icon: "minecraft:stick",
        command: "schem create",
        screen: None,
    },
    // The escape hatch for a selection the player does not want after all.
    Row {
        label: "schem_planner.ui.create_cancel",
        icon: "minecraft:barrier",
        command: "schem create cancel",
        screen: None,
    },
    // The rest of the jobs the command tree already had but no card offered. Every one of these is
    // a `/schem` usage registered in `commands.rs`; nothing here is invented, and the tooling gate
    // checks that.
    Row {
        label: "schem_planner.ui.verify",
        icon: "minecraft:spyglass",
        command: "schem verify",
        screen: None,
    },
    Row {
        label: "schem_planner.ui.place_once",
        icon: "minecraft:item_frame",
        command: "schem place once",
        screen: None,
    },
    Row {
        label: "schem_planner.ui.step_size",
        icon: "minecraft:rabbit_foot",
        command: "schem step",
        screen: None,
    },
    Row {
        label: "schem_planner.ui.sort",
        icon: "minecraft:hopper",
        command: "schem sort",
        screen: None,
    },
    Row {
        label: "schem_planner.ui.hud",
        icon: "minecraft:bell",
        command: "schem hud",
        screen: None,
    },
    Row {
        label: "schem_planner.ui.folder",
        icon: "minecraft:barrel",
        command: "schem folder",
        screen: None,
    },
    Row {
        label: "schem_planner.ui.export",
        icon: "minecraft:paper",
        command: "schem export",
        screen: None,
    },
    Row {
        label: "schem_planner.ui.layer_all",
        icon: "minecraft:sculk_sensor",
        command: "schem layer all",
        screen: None,
    },
    Row {
        label: "schem_planner.ui.holo_mode",
        icon: "minecraft:glowstone",
        command: "schem holo",
        screen: None,
    },
    Row {
        label: "schem_planner.ui.load_here",
        icon: "minecraft:lodestone",
        command: "schem load",
        screen: None,
    },
];

/// How many pages the rows span: seven rows — three lines of two plus one — a page.
///
/// Seven is a phone's limit, not a design choice: a 360x180 window at GUI scale 2 fits three card
/// lines between the header and the tabs, and a fourth would be drawn under the Done bar.
pub const PAGES: usize = 4;

/// The tab label for each page: what kind of job lives there.
pub const PAGE_KEYS: [&str; PAGES] = [
    "schem_planner.ui.page_place",
    "schem_planner.ui.page_tools",
    "schem_planner.ui.page_files",
    "schem_planner.ui.page_more",
];

/// The rows on `page`, in order.
pub fn page(page: usize) -> &'static [Row] {
    let per = ROWS.len().div_ceil(PAGES);
    let start = (page * per).min(ROWS.len());
    let end = (start + per).min(ROWS.len());
    &ROWS[start..end]
}

/// The English text for a row key, used when the language table has no entry.
///
/// The fallback used to be the key itself, so a miss drew `schem_planner.ui.load` on the card
/// instead of a word. These are the same strings as `en_us.json`, kept here so the screen is
/// readable even if the table fails to load.
pub fn fallback(key: &str) -> &'static str {
    match key {
        "schem_planner.ui.title" => "Litematica",
        "schem_planner.ui.load" => "Load a schematic",
        "schem_planner.ui.loaded" => "Loaded schematics",
        "schem_planner.ui.layer_up" => "Next layer",
        "schem_planner.ui.layer_down" => "Previous layer",
        "schem_planner.ui.rotate" => "Rotate 90",
        "schem_planner.ui.mirror" => "Mirror",
        "schem_planner.ui.easy_place" => "Easy Place",
        "schem_planner.ui.auto_place" => "Auto placer",
        "schem_planner.ui.move_here" => "Move here",
        "schem_planner.ui.drop_to_ground" => "Drop to ground",
        "schem_planner.ui.materials" => "Materials",
        "schem_planner.ui.layer_all" => "All layers",
        "schem_planner.ui.holo_save" => "Save hologram look",
        "schem_planner.ui.create" => "Create schematic",
        "schem_planner.ui.create_cancel" => "Cancel selection",
        "schem_planner.ui.verify" => "Verify build",
        "schem_planner.ui.place_once" => "Place once",
        "schem_planner.ui.step_size" => "Step size",
        "schem_planner.ui.sort" => "Sort materials",
        "schem_planner.ui.hud" => "HUD settings",
        "schem_planner.ui.folder" => "Schematic folder",
        "schem_planner.ui.export" => "Export plan",
        "schem_planner.ui.holo_mode" => "Hologram style",
        "schem_planner.ui.load_here" => "Load here",
        "schem_planner.ui.holo_saved" => "Hologram saved",
        "schem_planner.ui.no_schematic" => "No schematic loaded - tap Load",
        "schem_planner.ui.subtitle_loaded" => "%s | %sx%sx%s | %s | %s",
        "schem_planner.ui.subtitle_all" => "all layers",
        "schem_planner.ui.page_place" => "Place",
        "schem_planner.ui.page_tools" => "Tools",
        "schem_planner.ui.page_files" => "Files",
        "schem_planner.ui.page_more" => "More",
        // A key with no entry here still has to draw a word, never the key: the whole bug
        // this function exists to close was a card that read `schem_planner.ui.load`.
        _ => "?",
    }
}

/// Whether a row's job needs a schematic loaded to make sense (A4).
///
/// A phone taps a card and reads a chat error when nothing is loaded — "no placement" from
/// `next layer`, `rotate`, `materials` and the rest. Dimming those cards says the same thing
/// before the tap, and keeps the four rows that work on their own bright: opening the picker,
/// reading the list, creating a selection, and the folder the files live in.
pub fn needs_schematic(row: Row) -> bool {
    !matches!(
        row.label,
        "schem_planner.ui.load"
            | "schem_planner.ui.loaded"
            | "schem_planner.ui.create"
            | "schem_planner.ui.create_cancel"
            | "schem_planner.ui.folder"
            | "schem_planner.ui.hud"
            | "schem_planner.ui.sort"
            | "schem_planner.ui.step_size"
    )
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
    fn the_grid_splits_into_two_even_pages() {
        assert_eq!(ROWS.len(), 24);
        assert_eq!(ui_core_pages(), 4);
        for index in 0..PAGES {
            assert_eq!(page(index).len(), 6, "page {index} is not six rows");
        }
        // No row appears on both pages and none is lost.
        let mut seen: Vec<&str> = (0..PAGES)
            .flat_map(|index| page(index).iter())
            .map(|r| r.label)
            .collect();
        let total = seen.len();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), total, "a row is on both pages");
        assert_eq!(total, ROWS.len(), "a row is on neither page");
    }

    /// `PAGES` as a value, so the test reads the constant rather than restating it.
    fn ui_core_pages() -> usize {
        PAGES
    }

    #[test]
    fn every_row_that_has_a_command_sends_a_command_path() {
        for row in ROWS {
            // A row that opens a screen must still have a command, so the chat button and the
            // card cannot disagree, and the screen it names must be one of ours.
            if let Some(screen) = row.screen {
                assert!(
                    !row.command.is_empty(),
                    "{} opens {screen} but has no fallback command",
                    row.label
                );
                assert!(
                    screen.starts_with("schem_planner"),
                    "{} opens {screen}, which is not this mod's screen id space",
                    row.label
                );
            }
            match line_for(row) {
                Some(line) => {
                    assert!(line.starts_with('/'), "{line} would be sent as chat");
                    assert!(!line.starts_with("//"), "{line} has a doubled slash");
                    assert!(line.len() > 1, "{line} has no command");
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
                command: "",
                screen: None,
                icon: "",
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

    /// The bug the phone found: `schem layer` takes an optional *mode*, so `down` was parsed as
    /// one and refused. `down` and `up` are not modes in the command tree — the only modes are
    /// `here`, `~`, `~+N`, `~-N`, `<Y>`, `single`, `above`, `below`, `range`, `all`, `next`,
    /// `prev` and `at <Y>`.
    #[test]
    fn no_row_sends_a_bare_word_to_layer() {
        // `step` is the subcommand the arrows use; the rest are the layer modes the tree takes.
        const MODES: [&str; 12] = [
            "here", "~", "~+", "~-", "single", "above", "below", "range", "all", "next", "prev",
            "at",
        ];
        for row in ROWS {
            let Some(rest) = row.command.strip_prefix("schem layer ") else {
                continue;
            };
            let first = rest.split_whitespace().next().unwrap_or("");
            assert!(
                first == "step" || MODES.iter().any(|mode| first.starts_with(mode)),
                "row {:?} sends `{first}` to `schem layer`, which is not a layer mode",
                row.label
            );
        }
    }

    /// A step row must name `step`: `schem layer 1` would be read as absolute layer Y=1.
    #[test]
    fn the_arrows_step_rather_than_set() {
        for (label, want) in [
            ("schem_planner.ui.layer_up", "schem layer step 1"),
            ("schem_planner.ui.layer_down", "schem layer step -1"),
        ] {
            let row = ROWS
                .iter()
                .find(|row| row.label == label)
                .unwrap_or_else(|| panic!("no row for {label}"));
            assert_eq!(row.command, want, "{label} does not step a layer");
        }
    }

    /// The bug the phone showed: cards read `schem_planner.ui.load` instead of "Load a
    /// schematic". `tr` prefixes its key, so a full key passed through it missed twice over and
    /// the fallback was the key itself. Every key must now resolve to prose.
    #[test]
    fn every_key_has_prose_for_a_fallback_not_a_key() {
        let keys: Vec<&str> = ROWS
            .iter()
            .map(|row| row.label)
            .chain(PAGE_KEYS)
            .chain(["schem_planner.ui.title", "schem_planner.ui.no_schematic"])
            .collect();
        for key in keys {
            let text = fallback(key);
            assert_ne!(text, "?", "a row has no fallback text");
            assert!(
                !text.contains("schem_planner"),
                "{key} falls back to something that looks like a key: {text}"
            );
            assert!(!text.is_empty(), "{key} has an empty fallback");
        }
    }

    #[test]
    fn the_title_key_is_the_screens_own() {
        assert_eq!(TITLE_KEY, "schem_planner.ui.title");
    }

    #[test]
    fn every_row_has_a_translation_key_in_the_ui_family() {
        for row in ROWS {
            assert!(
                row.label.starts_with("schem_planner.ui."),
                "{} is not a ui key",
                row.label
            );
        }
    }
}

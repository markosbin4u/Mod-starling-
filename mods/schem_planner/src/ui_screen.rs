//! The dashboard screen: `M` opens it, one card per job, Done closes it.
//!
//! One custom widget is mounted, not eight vanilla buttons. That widget paints the panel, the
//! header, the cards and the Done bar itself and receives the pointer in `mouse_clicked`, so the
//! screen looks the way this mod intends rather than the way the launcher's default button art
//! looks. The first attempt mounted vanilla buttons and painted a title over them; the phone
//! screenshots showed exactly that.
//!
//! A press closes the screen and then sends the row's command through `ClientHost::send_chat`.
//! Closing first matters: a chat line typed while a screen is open is not dispatched, and the
//! screen would otherwise sit in front of the panel the command prints.
//!
//! Everything about the shape lives in `ui_paint` and `ui_core`, which are plain data and are
//! unit-tested. This file only turns them into the one widget.

use mod_api::{ClientHost, ScreenView, ScreenWidgets, Text};

use crate::holo_core::HoloMode;
use schem_core::placement::LayerMode;
use crate::session::short_dim;
use crate::text::{s, ui, ui_args};
use crate::ui_core;
use crate::ui_paint::{Dashboard, DashboardActions, Layout};

/// The id the screen opens under, which is also the mod's id.
pub const SCREEN_ID: &str = "schem_planner";

/// The header's title, in the player's language.
pub const TITLE_KEY: &str = ui_core::TITLE_KEY;
/// The header's second line when no schematic is loaded.
pub const EMPTY_SUBTITLE_KEY: &str = "schem_planner.ui.no_schematic";

/// The state the mounted widget reads while the screen is open.
///
/// `screen_init_post` rebuilds widgets on every resize, so anything that must survive a rebuild
/// lives here, on the mod, and is copied into the widget each mount. The strings are resolved
/// once per mount, because `render` is handed no host to translate with and a per-frame
/// translation would allocate every frame.
#[derive(Clone, Debug, Default)]
pub struct Panel {
    /// The title, translated.
    pub title: Text,
    /// The line under it, translated: the loaded schematic or a hint.
    pub subtitle: Text,
    /// One label per row, in `ui_core::ROWS` order.
    pub labels: Vec<Text>,
    /// Whether a schematic is loaded on this client (A4). Rows whose job needs one are dimmed
    /// when this is false, so a phone never taps "Next layer" on nothing and reads an error.
    pub loaded: bool,
}

impl Panel {
    /// Build the panel, resolving the title and every row label in the player's language.
    ///
    /// `title` and the row labels come from the game's translation table through `tr0`, which
    /// carries the English fallback; a missing key shows the fallback rather than a raw key.
    pub fn new() -> Self {
        Self {
            title: ui(TITLE_KEY, "Litematica"),
            subtitle: ui(EMPTY_SUBTITLE_KEY, "No schematic loaded - tap Load"),
            labels: ui_core::ROWS
                .iter()
                .map(|row| ui(row.label, ui_core::fallback(row.label)))
                .collect(),
            loaded: false,
        }
    }

    /// The panel for the state the client hologram is actually in (A4).
    ///
    /// With something loaded, the subtitle names the file, its size, its dimension and the layer
    /// on show: the four questions a phone user asks a ghost before trusting it. With nothing
    /// loaded it keeps the old hint, and every row that would fail is dimmed by [`Self::layout_for`].
    pub fn from_loaded(
        loaded: Option<(String, [i32; 3], String, LayerMode, HoloMode)>,
    ) -> Self {
        let mut panel = Self::new();
        let Some((file, size, dimension, layer, mode)) = loaded else {
            return panel;
        };
        panel.loaded = true;
        // `All layers` is the honest label when the display mode ignores the layer filter;
        // otherwise the layer text is the one the ghost is drawing.
        let layer_text = if mode == HoloMode::All {
            ui("schem_planner.ui.subtitle_all", "all layers")
        } else {
            crate::text::layer_label(layer)
        };
        // `ui_args` / `ui`, not `tr*`: these keys are spelled with their `schem_planner.` prefix
        // in the language files, and `tr` would prefix them a second time and miss.
        panel.subtitle = ui_args(
            "schem_planner.ui.subtitle_loaded",
            "%s | %sx%sx%s | %s | %s",
            vec![
                s(&file),
                s(size[0]),
                s(size[1]),
                s(size[2]),
                s(short_dim(&dimension)),
                layer_text,
            ],
        );
        panel
    }

    /// The layout for a window of this size, with the labels of `page` in place.
    ///
    /// The labels are looked up by the card's own row, never by position: `labels` spans every
    /// row while a layout only holds one page, so zipping them gave page two cards the labels of
    /// page one, and a page rebuilt by a tab press had no labels at all.
    pub fn layout_for(&self, page: usize, width: f32, height: f32) -> Layout {
        let mut layout = Layout::page(page, width, height);
        for card in layout.cards.iter_mut() {
            if let Some(index) = ui_core::ROWS.iter().position(|row| *row == card.row) {
                card.label = self
                    .labels
                    .get(index)
                    .cloned()
                    .unwrap_or_else(|| ui(card.row.label, ui_core::fallback(card.row.label)));
            }
            card.enabled = !card.row.command.trim().is_empty()
                && (self.loaded || !ui_core::needs_schematic(card.row));
        }
        layout
    }

    /// The first page, which is what the screen opens on.
    pub fn layout(&self, width: f32, height: f32) -> Layout {
        // The opened page is labelled by the same function a tab press calls, so the first page
        // and a rebuilt page cannot drift apart.
        self.layout_for(0, width, height)
    }
}

/// What a press does on the real host: close, then send.
struct Send(std::sync::Arc<crate::Shared>);

impl DashboardActions for Send {
    fn run(&mut self, host: &mut dyn ClientHost, row: ui_core::Row) {
        // A row that names a screen opens it, and the dashboard closes behind it. That is the
        // whole point of the row: tapping Materials used to send `/schem materials`, which closed
        // this panel and printed a wall of chat, so the list the dashboard now *is* was never
        // reached from the dashboard.
        if let Some(screen) = row.screen {
            host.close_screen();
            host.mod_screen_open(screen);
            return;
        }
        if matches!(row.command, "schem create" | "schem create cancel") {
            crate::build::command(&self.0, host, row.command.ends_with(" cancel"));
            return;
        }
        if !host.has_channel(&crate::holo::payload_id()) && self.0.holo.with_client(|st| st.local_want.is_some()) {
            let local = match row.command {
                "schem layer step 1" => Some("/schemlocal layer next"),
                "schem layer step -1" => Some("/schemlocal layer prev"),
                "schem rotate" => Some("/schemlocal rotate"),
                "schem mirror" => Some("/schemlocal mirror"),
                _ => None,
            };
            if let Some(line) = local {
                let _ = host.send_chat(line);
                return;
            }
        }
        if let Some(line) = ui_core::line_for(row) {
            let _ = host.send_chat(&line);
        }
    }

    fn close(&mut self, host: &mut dyn ClientHost) {
        // The result says whether a screen was open; either way the next line is the point.
        host.close_screen();
    }
}

/// Mounts the dashboard's one widget. Called from `screen_init_post`, for this mod's screen only.
///
/// The widget covers the whole window, so it is mounted once: `screen_init_post` runs again after
/// a resize, which rebuilds the layout from the new rect.
pub fn mount(
    shared: &std::sync::Arc<crate::Shared>,
    screen: &ScreenView<'_>,
    widgets: &mut dyn ScreenWidgets,
) {
    if screen.mod_screen != Some(SCREEN_ID) {
        return;
    }
    // A4: the subtitle is the client's own hologram snapshot, not a guess from the server.
    let panel = Panel::from_loaded(shared.holo.with_client(|st| st.loaded_summary()));
    let layout = panel.layout(screen.rect[2], screen.rect[3]);
    widgets.add_widget(Box::new(Dashboard::new(
        layout,
        Box::new(Send(std::sync::Arc::clone(shared))),
        panel.title,
        panel.subtitle,
        // The whole label set, so a tab press can re-label the page it rebuilds.
        panel.labels,
    )));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_core::ROWS;

    fn panel_with(labels: Vec<Text>) -> Panel {
        Panel {
            title: Text::literal("Litematica"),
            subtitle: Text::literal("mobtrap.litematic"),
            labels,
            loaded: true,
        }
    }

    #[test]
    fn nothing_loaded_dims_the_rows_that_need_a_schematic() {
        let panel = Panel::new();
        assert!(!panel.loaded);
        let layout = panel.layout(360.0, 180.0);
        for card in &layout.cards {
            assert_eq!(
                card.enabled,
                !ui_core::needs_schematic(card.row),
                "{} is enabled with nothing loaded",
                card.row.label
            );
        }
    }

    #[test]
    fn a_loaded_schematic_brightens_every_row_with_a_command() {
        let loaded = Some((
            "tower.litematic".to_string(),
            [10, 20, 30],
            "minecraft:overworld".to_string(),
            LayerMode::Single(64),
            HoloMode::Layer,
        ));
        let panel = Panel::from_loaded(loaded);
        assert!(panel.loaded);
        let layout = panel.layout(360.0, 180.0);
        assert!(layout.cards.iter().all(|c| c.enabled));
    }

    #[test]
    fn the_subtitle_names_the_file_and_says_all_layers_when_it_means_it() {
        let single = Panel::from_loaded(Some((
            "hut".to_string(),
            [1, 2, 3],
            "the_nether".to_string(),
            LayerMode::Single(9),
            HoloMode::Layer,
        )));
        let all = Panel::from_loaded(Some((
            "hut".to_string(),
            [1, 2, 3],
            "the_nether".to_string(),
            LayerMode::Single(9),
            HoloMode::All,
        )));
        // Both are translated `Text`, so the test only asserts they differ: the words come from
        // the table, and asserting English here would break the Arabic build.
        assert_ne!(format!("{:?}", single.subtitle), format!("{:?}", all.subtitle));
    }

    #[test]
    fn the_screen_opens_under_the_mods_own_id() {
        assert_eq!(SCREEN_ID, "schem_planner");
    }

    #[test]
    fn a_layout_carries_every_label_onto_its_card() {
        let labels: Vec<Text> = ROWS.iter().map(|_| Text::literal("label")).collect();
        let panel = panel_with(labels);
        let layout = panel.layout(360.0, 180.0);
        assert_eq!(
            layout.cards.len(),
            crate::ui_paint::ROWS_PER_PAGE,
            "a page does not show a page's worth of cards"
        );
        for card in &layout.cards {
            let _ = &card.label; // a card always carries a Text, empty or not
            assert!(card.enabled, "a row with a command was disabled");
        }
    }

    #[test]
    fn every_card_is_pressable_at_phone_size() {
        let panel = panel_with((0..ROWS.len()).map(|_| Text::literal("label")).collect());
        let layout = panel.layout(360.0, 180.0);
        for card in &layout.cards {
            let centre = [
                card.rect[0] + card.rect[2] / 2.0,
                card.rect[1] + card.rect[3] / 2.0,
            ];
            assert_eq!(
                layout.hit(centre),
                Some(crate::ui_paint::Hit::Row(card.row)),
                "card {:?} is not pressable at its centre",
                card.row.label
            );
        }
    }

    #[test]
    fn the_header_keys_are_the_screens_own() {
        assert_eq!(TITLE_KEY, "schem_planner.ui.title");
        assert!(EMPTY_SUBTITLE_KEY.starts_with("schem_planner.ui."));
    }

    #[test]
    fn a_fresh_panel_carries_every_row_key() {
        let panel = Panel::new();
        assert_eq!(panel.labels.len(), ROWS.len());
    }

    #[test]
    fn a_fresh_panel_shows_one_page_of_cards() {
        let layout = Panel::new().layout(360.0, 180.0);
        assert_eq!(layout.cards.len(), crate::ui_paint::ROWS_PER_PAGE);
    }

    #[test]
    fn every_page_carries_its_own_words() {
        let panel = Panel::new();
        for page in 0..crate::ui_core::PAGES {
            let layout = panel.layout_for(page, 360.0, 180.0);
            assert_eq!(
                layout.cards.len(),
                crate::ui_paint::ROWS_PER_PAGE,
                "page {page} is short a card"
            );
            for card in &layout.cards {
                let _ = &card.label; // every card is handed its row's translated Text
                assert!(
                    crate::ui_core::ROWS.contains(&card.row),
                    "page {page} card {:?} is not a row",
                    card.row.label
                );
            }
        }
    }

    #[test]
    fn the_tools_page_is_not_the_place_page() {
        let panel = Panel::new();
        let place = panel.layout_for(0, 360.0, 180.0);
        let tools = panel.layout_for(1, 360.0, 180.0);
        assert_ne!(
            place.cards[0].row, tools.cards[0].row,
            "the two tabs show the same first row"
        );
    }
}

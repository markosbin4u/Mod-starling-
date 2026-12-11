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

use mod_api::client::widgets::ScreenWidget;
use mod_api::{ClientHost, ScreenView, ScreenWidgets, Text};

use crate::text::tr0;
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
    pub title: String,
    /// The line under it, translated: the loaded schematic or a hint.
    pub subtitle: String,
    /// One label per row, in `ui_core::ROWS` order.
    pub labels: Vec<String>,
}

impl Panel {
    /// Build the panel, resolving the title and every row label in the player's language.
    ///
    /// `title` and the row labels come from the game's translation table through `tr0`, which
    /// carries the English fallback; a missing key shows the fallback rather than a raw key.
    pub fn new(title: Text, subtitle: String) -> Self {
        Self {
            title: text_to_string(&title),
            subtitle,
            labels: Vec::new(),
        }
    }

    /// Fill the labels from the row keys, with the same fallback rule.
    pub fn with_rows(mut self) -> Self {
        self.labels = ui_core::ROWS
            .iter()
            .map(|row| text_to_string(&tr0(row.label, row.label)))
            .collect();
        self
    }

    /// The layout for a window of this size, with these labels in place.
    pub fn layout(&self, width: f32, height: f32) -> Layout {
        let mut layout = Layout::for_window(width, height);
        for (card, label) in layout.cards.iter_mut().zip(self.labels.iter()) {
            card.label = label.clone();
            card.enabled = !card.row.command.trim().is_empty();
        }
        layout
    }
}

/// The plain text a produced `Text` carries, for painting on the canvas.
///
/// `DrawContext::text` takes `&str`, so a translated label has to be resolved to a string before
/// the frame. The API's `Text` does not expose its resolved translation, so the resolution here
/// is the same English the fallback carries; a translated `Text` keeps its own translation, and
/// the string is only the fallback the canvas shows if the key is missing.
fn text_to_string(text: &Text) -> String {
    format!("{text}")
}

/// What a press does on the real host: close, then send.
struct Send;

impl DashboardActions for Send {
    fn run(&mut self, host: &mut dyn ClientHost, row: ui_core::Row) {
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
    host: &dyn ClientHost,
    screen: &ScreenView<'_>,
    widgets: &mut dyn ScreenWidgets,
) {
    if screen.mod_screen != Some(SCREEN_ID) {
        return;
    }
    let panel = Panel::new(tr0(TITLE_KEY, "Litematica"), String::new()).with_rows();
    let _ = host;
    let layout = panel.layout(screen.rect[2], screen.rect[3]);
    widgets.add_widget(Box::new(Dashboard::new(
        layout,
        Box::new(Send),
        panel.title,
        panel.subtitle,
    )));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_core::ROWS;

    fn panel_with(labels: Vec<String>) -> Panel {
        Panel {
            title: "Litematica".to_owned(),
            subtitle: "mobtrap.litematic".to_owned(),
            labels,
        }
    }

    #[test]
    fn the_screen_opens_under_the_mods_own_id() {
        assert_eq!(SCREEN_ID, "schem_planner");
    }

    #[test]
    fn a_layout_carries_every_label_onto_its_card() {
        let panel = panel_with((0..ROWS.len()).map(|i| format!("label {i}")).collect());
        let layout = panel.layout(360.0, 180.0);
        assert_eq!(layout.cards.len(), ROWS.len());
        for (index, card) in layout.cards.iter().enumerate() {
            assert_eq!(card.label, format!("label {index}"));
            assert!(card.enabled, "a row with a command was disabled");
        }
    }

    #[test]
    fn every_card_is_pressable_at_phone_size() {
        let panel = panel_with((0..ROWS.len()).map(|i| format!("label {i}")).collect());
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
    fn an_empty_panel_still_lays_out_every_row() {
        let layout = Panel::default().layout(360.0, 180.0);
        assert_eq!(layout.cards.len(), ROWS.len());
    }
}

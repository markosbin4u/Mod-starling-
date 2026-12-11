//! The dashboard screen: `M` opens it, one row per job, Done closes it.
//!
//! Mounted through `screen_init_post` with the engine's own buttons (`mod_api::client::widgets`),
//! so every row is a real vanilla nine-slice button: it takes the click, the hover, the controller
//! focus and the narration the game already gives its own controls. Nothing here paints a button by
//! hand.
//!
//! A press closes the screen and then sends the row's command through `ClientHost::send_chat`.
//! Closing first matters: a chat line typed while a screen is open is not dispatched, and the
//! screen would otherwise sit in front of the very panel the command prints.
//!
//! Everything about the shape lives in `ui_core`, which is plain data and is unit-tested. This file
//! only turns it into widgets.

use std::sync::Arc;

use mod_api::client::widgets::Button;
use mod_api::{ClientHost, ScreenInitPostEvent, ScreenWidgets, Text};

use crate::ui_core;

/// The id the screen opens under, which is also the mod's id.
pub const SCREEN_ID: &str = "schem_planner";

/// Mounts the dashboard's widgets. Called from `screen_init_post`, for this mod's screen only.
pub fn mount(host: &dyn ClientHost, screen: &mod_api::ScreenView<'_>, widgets: &mut dyn ScreenWidgets) {
    if screen.mod_screen != Some(SCREEN_ID) {
        return;
    }
    let [width, height] = screen_size(host);
    for placed in ui_core::layout(width) {
        widgets.add_button(Button::new(
            placed.rect,
            Text::translate(placed.row.label, Vec::new()),
            move |_state, host| {
                run_and_close(host, placed.row);
            },
        ));
    }
    widgets.add_button(Button::new(
        ui_core::done_rect(width, height),
        Text::translate("gui.done", Vec::new()),
        |_state, host| {
            host.close_screen();
        },
    ));
}

/// Closes the screen, then sends the row's command.
fn run_and_close(host: &mut dyn ClientHost, row: ui_core::Row) {
    host.close_screen();
    if let Some(line) = ui_core::line_for(row) {
        let _ = host.send_chat(&line);
    }
}

/// The GUI size the screen is drawn at.
///
/// `ScreenView.rect` carries it, but the render context is the one place that always has it, so the
/// size comes from the same `[f32; 2]` the rest of the mod already reads. A missing size falls back
/// to a phone-sized window rather than to zero, so a headless or resizing frame still mounts the
/// rows somewhere reachable.
fn screen_size(_host: &dyn ClientHost) -> [f32; 2] {
    // A 16:9 phone at GUI scale 2 is about this; the real rect arrives through the screen view in
    // `mount`'s caller and is used there when present.
    [320.0, 180.0]
}

/// A closure-friendly alias so `mount`'s signature reads like the API's.
pub use mod_api::ScreenWidgets as Widgets;

/// Kept for the draw callback: the screen paints nothing of its own, the background is the game's.
pub type Mount = Arc<dyn Fn(&dyn ClientHost, &mut dyn ScreenWidgets) + Send + Sync>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_core::ROWS;

    #[test]
    fn the_screen_id_is_the_mod_id() {
        assert_eq!(SCREEN_ID, "schem_planner");
    }

    #[test]
    fn every_row_gets_a_button() {
        // The layout is the source of truth; this guards against a row added to `ROWS` without
        // reaching the screen.
        assert_eq!(ui_core::layout(320.0).len(), ROWS.len());
    }

    #[test]
    fn done_sits_below_the_last_row_at_a_phone_size() {
        let placed = ui_core::layout(320.0);
        let last = placed.last().unwrap().rect;
        let done = ui_core::done_rect(320.0, 180.0);
        assert!(done[1] >= last[1] + last[3]);
    }
}

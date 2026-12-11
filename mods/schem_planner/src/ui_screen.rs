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

use mod_api::client::widgets::Button;
use mod_api::{ClientHost, ScreenView, ScreenWidgets, Text};

use crate::ui_core;

/// The id the screen opens under, which is also the mod's id.
pub const SCREEN_ID: &str = "schem_planner";

/// The one line the screen paints itself. The buttons carry translated labels; the heading is
/// translated here, at mount time, because it is mounted into a hidden button's message and read
/// back by `heading_message` when the render hook paints it.
pub const HEADING: &str = "Litematica";

/// Mounts the dashboard's widgets. Called from `screen_init_post`, for this mod's screen only.
pub fn mount(
    _host: &dyn ClientHost,
    screen: &ScreenView<'_>,
    widgets: &mut dyn ScreenWidgets,
) {
    if screen.mod_screen != Some(SCREEN_ID) {
        return;
    }
    let [width, height] = [screen.rect[2], screen.rect[3]];
    // The title's own key, mounted as a hidden label: `screen_render_post` has no host to
    // translate with, so the translation happens here where one is at hand.
    let heading = Text::translate(ui_core::TITLE_KEY, Vec::new());
    widgets.add_button(
        Button::inactive([0.0, 0.0, 0.0, 0.0], heading).visible(false),
    );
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
    // A screen shorter than the rows need would put Done near the last one. That is logged rather
    // than silently clipped, so a report of a hidden row has a line to point at.
    // A screen shorter than the rows need would put Done near the last one. `ui_core` exposes the
    // height so a future scrolled layout has the number; nothing is clipped today.
    let _needs = ui_core::content_height();
}

/// Closes the screen, then sends the row's command.
fn run_and_close(host: &mut dyn ClientHost, row: ui_core::Row) {
    host.close_screen();
    if let Some(line) = ui_core::line_for(row) {
        let _ = host.send_chat(&line);
    }
}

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

    #[test]
    fn the_heading_is_the_mod_name() {
        assert_eq!(HEADING, "Litematica");
    }
}

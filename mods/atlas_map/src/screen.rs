//! The waypoint screen: the saved Y levels, the waypoint list, one name field and the buttons
//! that add, delete, pin and toggle.
//!
//! The list is one custom [`ScreenWidget`] that reads the book every frame, so adding or deleting
//! a point never leaves a stale row behind and never needs widgets rebuilt while a screen is open.
//! The translated title, hint and status line are drawn in `screen_render_post` around it.

use std::sync::{Arc, Mutex};

use mod_api::client::widgets::{Button, ScreenWidget, TextField};
use mod_api::{ClientHost, DrawContext, ScreenInitPostEvent, ScreenRenderPostEvent, Text};

use crate::text;
use crate::{lock, Core, Draft};

/// Tallest the list gets before it scrolls, in rows.
pub const MAX_ROWS: usize = 6;
/// The shared Sunrise dark card, the same tones the disc and the settings pages use.
const CARD: u32 = 0xF2_0F_11_18;
/// Sunrise orange: the accent edge, the selected row, the focus ring.
const ACCENT: u32 = 0xFF_F9_80_1D;
const ACCENT_DIM: u32 = 0x3D_F9_80_1D;
/// The list's own well, a shade below the card.
const WELL: u32 = 0xC8_0A_0C_12;
/// Row hover, and the selected row.
const HOVER: u32 = 0x18_FF_FF_FF;
/// Text: a waypoint's name, a saved level's label, the title, the muted line.
const TEXT: u32 = 0xFF_E8_EA_EE;
const TEXT_LEVEL: u32 = 0xFF_8F_D6_A9;
const TITLE: u32 = 0xFF_F9_80_1D;
const MUTED: u32 = 0xFF_9A_A2_AE;
/// Height of one row, in GUI pixels.
const ROW_H: f32 = 13.0;

/// One line of the screen's combined list.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The waypoint this row deletes, when the row is a point.
    pub waypoint: Option<String>,
    /// The Y this row pins, when the row is a saved level.
    pub level: Option<i32>,
    /// What `render` draws: marker, label and coordinates, trimmed to the panel.
    line: String,
}

/// A stable name for one row, so a selection survives rows being inserted above it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    Level(i32),
    Point(String),
}

impl Row {
    fn key(&self) -> Key {
        match (&self.waypoint, self.level) {
            (Some(name), _) => Key::Point(name.clone()),
            (None, Some(y)) => Key::Level(y),
            _ => Key::Level(0),
        }
    }
}

/// What the last press did, drawn under the buttons.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Status {
    #[default]
    None,
    Added,
    LevelSaved,
    Removed,
    Full,
    NoName,
    NothingSelected,
    Saved,
    MapOn,
    MapOff,
}

/// The combined list for `core`'s dimension: saved levels first, then waypoints.
pub fn rows(core: &Core) -> Vec<Row> {
    let mut rows = Vec::new();
    for (label, y) in core.book.levels(&core.dimension) {
        rows.push(Row {
            waypoint: None,
            level: Some(*y),
            line: format!("\u{25c6} Y {y}   {label}"),
        });
    }
    for wp in core.book.list(&core.dimension) {
        rows.push(Row {
            waypoint: Some(wp.name.clone()),
            level: None,
            line: format!("\u{25cf} {}   {} {} {}", wp.name, wp.x, wp.y, wp.z),
        });
    }
    rows
}

/// How many rows fit in a list `rect` tall.
fn visible_rows(rect: [f32; 4]) -> usize {
    (((rect[3] - 2.0) / ROW_H).floor() as usize).clamp(2, MAX_ROWS)
}

/// The rectangles of one layout, in GUI pixels, fitted to the screen.
struct Layout {
    panel: [f32; 4],
    title: [f32; 2],
    list: [f32; 4],
    field: [f32; 4],
    buttons: [[f32; 4]; 8],
    status: [f32; 2],
}

impl Layout {
    /// Fit the panel to `rect`: shrink the list first, then the button rows, so the whole panel
    /// always stays inside a phone-sized screen.
    fn new(rect: [f32; 4]) -> Self {
        let width = (rect[2] - 16.0).clamp(160.0, 330.0);
        let left = rect[0] + (rect[2] - width) / 2.0;
        let top = rect[1] + 14.0;
        let title_h = 14.0;
        let field_h = 20.0;
        let field_gap = 6.0;
        let row_gap = 4.0;
        // Four rows of two buttons, then the status line and the panel's own padding.
        let button_rows = 4.0;
        let bh = 20.0;
        // Everything above and below the list, including the panel's own padding: 10 px above
        // the title, the status line, and 14 px below it.
        let fixed = 10.0
            + title_h
            + field_h
            + field_gap
            + row_gap
            + button_rows * (bh + row_gap)
            + 2.0
            + 14.0;
        let spare = (rect[3] - fixed).max(0.0);
        let rows = ((spare / ROW_H).floor() as usize).clamp(2, MAX_ROWS);
        let list_top = top + title_h;
        let list_height = rows as f32 * ROW_H;
        let field_top = list_top + list_height + field_gap;
        let buttons_top = field_top + field_h + row_gap;
        let bw = (width - 8.0) / 2.0;
        let mut buttons = [[0.0; 4]; 8];
        for (index, slot) in buttons.iter_mut().enumerate() {
            let column = (index % 2) as f32;
            let row = (index / 2) as f32;
            *slot = [
                left + column * (bw + 8.0),
                buttons_top + row * (bh + row_gap),
                bw,
                bh,
            ];
        }
        let status_top = buttons_top + button_rows * (bh + row_gap) + 2.0;
        // A screen shorter than the fixed furniture still gets a panel that ends inside it.
        let panel_height = (status_top - top + 24.0).min((rect[1] + rect[3]) - (top - 10.0));
        Self {
            panel: [left - 8.0, top - 10.0, width + 16.0, panel_height],
            title: [left, top],
            list: [left, list_top, width, list_height],
            field: [left, field_top, width, field_h],
            buttons,
            status: [left, status_top],
        }
    }
}

/// The scrolling list: draws the rows and turns a click into a selection (or a pin).
struct List {
    rect: [f32; 4],
    core: Arc<Mutex<Core>>,
    draft: Arc<Mutex<Draft>>,
}

impl List {
    /// The list-relative row under `mouse`, if the pointer is inside the box.
    fn slot_at(&self, mouse: [f32; 2]) -> Option<usize> {
        let [x, y, w, h] = self.rect;
        if mouse[0] < x || mouse[0] > x + w || mouse[1] < y || mouse[1] > y + h {
            return None;
        }
        let slot = ((mouse[1] - y) / ROW_H).floor() as usize;
        (slot < visible_rows(self.rect)).then_some(slot)
    }
}

impl ScreenWidget for List {
    fn bounds(&self) -> [f32; 4] {
        self.rect
    }

    fn render(
        &mut self,
        _host: &dyn ClientHost,
        draw: &mut dyn DrawContext,
        mouse: [f32; 2],
        hovered: bool,
        _focused: bool,
        _partial_tick: f32,
    ) {
        let list = rows(&lock(&self.core));
        let (selected, scroll) = {
            let state = lock(&self.draft);
            (state.selected.clone(), state.scroll)
        };
        let visible = visible_rows(self.rect);
        let scroll = scroll.min(list.len().saturating_sub(visible.min(list.len())));
        let [x, y, w, h] = self.rect;
        draw.fill([x, y, w, h], WELL);
        let hovering = if hovered { self.slot_at(mouse) } else { None };
        for slot in 0..visible {
            let index = scroll + slot;
            let Some(row) = list.get(index) else {
                break;
            };
            let top = y + slot as f32 * ROW_H;
            if selected.as_ref() == Some(&row.key()) {
                // Selected: an accent bar down the left and a wash across the row.
                draw.fill([x, top, w, ROW_H], ACCENT_DIM);
                draw.fill([x, top, 2.0, ROW_H], ACCENT);
            } else if hovering == Some(slot) {
                draw.fill([x, top, w, ROW_H], HOVER);
            }
            let colour = if row.level.is_some() { TEXT_LEVEL } else { TEXT };
            let line = trim(&row.line, w);
            draw.text(&line, [x + 2.0, top + 2.0], colour, false);
        }
    }

    fn mouse_clicked(
        &mut self,
        _host: &mut dyn ClientHost,
        mouse: [f32; 2],
        button: i32,
        _modifiers: u32,
        _double_click: bool,
    ) -> bool {
        if button != 0 {
            return false;
        }
        let Some(slot) = self.slot_at(mouse) else {
            return false;
        };
        let visible = visible_rows(self.rect);
        let list = rows(&lock(&self.core));
        let index = {
            let state = lock(&self.draft);
            state.scroll.min(list.len().saturating_sub(visible.min(list.len()))) + slot
        };
        let Some(row) = list.get(index).cloned() else {
            return false;
        };
        let key = row.key();
        if let Some(y) = row.level {
            // A second tap on a saved level pins that slice: the reason the list exists.
            let again = lock(&self.draft).selected.as_ref() == Some(&key);
            if again {
                lock(&self.core).preset = Some(y);
                lock(&self.draft).status = Status::Saved;
                return true;
            }
        }
        lock(&self.draft).selected = Some(key);
        true
    }

    fn mouse_scrolled(
        &mut self,
        _host: &mut dyn ClientHost,
        _mouse: [f32; 2],
        scroll: [f64; 2],
        _modifiers: u32,
    ) -> bool {
        if scroll[1] == 0.0 {
            return false;
        }
        let visible = visible_rows(self.rect);
        let total = rows(&lock(&self.core)).len();
        let mut state = lock(&self.draft);
        let max = total.saturating_sub(visible);
        let step = if scroll[1] < 0.0 { -1 } else { 1 };
        let next = (state.scroll as i64 + step).clamp(0, max as i64) as usize;
        let moved = next != state.scroll;
        state.scroll = next;
        moved
    }
}

/// The longest start of `line` that fits `width`, with an ellipsis, on a 6-pixel glyph estimate.
fn trim(line: &str, width: f32) -> String {
    let budget = ((width - 6.0) / 6.0).max(4.0) as usize;
    if line.chars().count() <= budget {
        return line.to_string();
    }
    let mut out: String = line.chars().take(budget.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Mount the screen's widgets. `Arc`s are cloned so a press can edit the book.
pub fn init(
    _host: &dyn ClientHost,
    event: &mut ScreenInitPostEvent<'_>,
    core: Arc<Mutex<Core>>,
    draft: Arc<Mutex<Draft>>,
) {
    let layout = Layout::new(event.screen.rect);

    event.widgets.add_widget(Box::new(List {
        rect: layout.list,
        core: Arc::clone(&core),
        draft: Arc::clone(&draft),
    }));

    // The name field: what Add and Save level use.
    let changed = Arc::clone(&draft);
    let field = TextField::new(layout.field, crate::waypoints::MAX_NAME)
        .value(lock(&draft).name.clone())
        .hint(text::tr0("gui.name_hint", "Name"))
        .on_change(move |value, _host| {
            lock(&changed).name = value.to_owned();
        });
    let field_id = event.widgets.add_text_field(field);
    let _ = event.widgets.set_initial_focus(field_id);

    // Scroll: one page up or down.
    let up_draft = Arc::clone(&draft);
    event.widgets.add_button(Button::new(
        layout.buttons[0],
        text::tr0("gui.up", "▲ Up"),
        move |_, _host| {
            let visible = visible_rows(layout.list);
            let mut state = lock(&up_draft);
            state.scroll = state.scroll.saturating_sub(visible);
        },
    ));
    let down_core = Arc::clone(&core);
    let down_draft = Arc::clone(&draft);
    event.widgets.add_button(Button::new(
        layout.buttons[1],
        text::tr0("gui.down", "▼ Down"),
        move |_, _host| {
            let visible = visible_rows(layout.list);
            let total = rows(&lock(&down_core)).len();
            let max = total.saturating_sub(visible);
            let mut state = lock(&down_draft);
            state.scroll = (state.scroll + visible).min(max);
        },
    ));

    // Add the named point at the player's feet.
    let add_core = Arc::clone(&core);
    let add_draft = Arc::clone(&draft);
    event.widgets.add_button(Button::new(
        layout.buttons[2],
        text::tr0("gui.add", "Add here"),
        move |_, host| {
            let name = lock(&add_draft).name.clone();
            let mut book = lock(&add_core);
            let result = crate::Mod::add_here(host, &mut book, &name);
            drop(book);
            let mut state = lock(&add_draft);
            // The field keeps the typed text (a mounted field's value has no live setter), so
            // `Draft::name` never disagrees with what the player sees; the press only reports.
            state.status = match result {
                Ok(_) => Status::Added,
                Err(message) => {
                    // The exact reason goes to the action bar; the status line stays short.
                    let _ = host.set_overlay_message(message, false);
                    Status::NoName
                }
            };
        },
    ));

    // Save the player's Y as a named level.
    let save_core = Arc::clone(&core);
    let save_draft = Arc::clone(&draft);
    event.widgets.add_button(Button::new(
        layout.buttons[3],
        text::tr0("gui.save_level", "Save level"),
        move |_, host| {
            let name = lock(&save_draft).name.clone();
            let mut book = lock(&save_core);
            let result = crate::Mod::save_level(host, &mut book, &name);
            drop(book);
            let mut state = lock(&save_draft);
            state.status = match result {
                Ok(_) => Status::LevelSaved,
                Err(message) => {
                    let _ = host.set_overlay_message(message, false);
                    Status::Full
                }
            };
        },
    ));

    // Cycle the slice: surface → each saved level → surface.
    let cycle_core = Arc::clone(&core);
    let cycle_draft = Arc::clone(&draft);
    event.widgets.add_button(Button::new(
        layout.buttons[4],
        text::tr0("gui.cycle", "Cycle slice"),
        move |_, _host| {
            let preset = crate::Mod::cycle_slice(&mut lock(&cycle_core));
            lock(&cycle_draft).status = if preset.is_some() {
                Status::Saved
            } else {
                Status::None
            };
        },
    ));

    // Delete the selected row.
    let delete_core = Arc::clone(&core);
    let delete_draft = Arc::clone(&draft);
    event.widgets.add_button(Button::new(
        layout.buttons[5],
        text::tr0("gui.delete", "Delete"),
        move |_, host| {
            let key = lock(&delete_draft).selected.clone();
            let mut book = lock(&delete_core);
            let result = crate::Mod::delete_selected(host, &mut book, key);
            drop(book);
            let mut state = lock(&delete_draft);
            state.status = match result {
                Ok(()) => {
                    state.selected = None;
                    Status::Removed
                }
                Err(message) => {
                    let _ = host.set_overlay_message(message, false);
                    Status::NothingSelected
                }
            };
        },
    ));

    // The map switch, so a phone can hide the disc without leaving the game.
    let toggle_core = Arc::clone(&core);
    let toggle_draft = Arc::clone(&draft);
    event.widgets.add_button(Button::new(
        layout.buttons[6],
        text::tr0("gui.toggle", "Map on/off"),
        move |_state, host| {
            let key = lock(&toggle_core).map_key;
            let Some(key) = key else {
                return;
            };
            let on = host.setting_bool(key).unwrap_or(true);
            let _ = host.set_setting(key, mod_api::SettingValue::Toggle(!on));
            // The status line under the buttons says what the switch became; the button's own
            // label stays "Map on/off", so it never turns into a state display.
            lock(&toggle_draft).status = if on {
                Status::MapOff
            } else {
                Status::MapOn
            };
        },
    ));

    // Close.
    event.widgets.add_button(Button::new(
        layout.buttons[7],
        text::tr0("gui.close", "Close"),
        |_, host| {
            let _ = host.close_screen();
        },
    ));
}

/// Draw the panel, the title and the status line over the screen.
pub fn render(
    _host: &dyn ClientHost,
    event: &mut ScreenRenderPostEvent<'_>,
    core: &Mutex<Core>,
    draft: &Mutex<Draft>,
) {
    let layout = Layout::new(event.screen.rect);
    let status = lock(draft).status;
    let preset = lock(core).preset;
    let empty = rows(&lock(core)).is_empty();

    event.draw.fill(
        [
            layout.panel[0] + 1.0,
            layout.panel[1] + 2.0,
            layout.panel[2],
            layout.panel[3],
        ],
        0x55_00_00_00,
    );
    event.draw.fill(layout.panel, CARD);
    event.draw.fill(
        [layout.panel[0], layout.panel[1], layout.panel[2], 2.0],
        ACCENT,
    );
    let pinned = match preset {
        Some(y) => text::tr1("gui.pinned", "Slice pinned at Y %s", text::s(y)),
        None => text::tr0("gui.auto", "Slice: automatic"),
    };
    let pinned_width = event.draw.text_width_styled(&pinned);
    let right = layout.panel[0] + layout.panel[2] - 8.0;
    let pinned_at = [
        (right - pinned_width).max(layout.title[0]),
        layout.title[1] + 11.0,
    ];
    // The empty notice sits mid-list, so it never collides with a row's baseline.
    let hint_at = [
        layout.list[0] + 6.0,
        layout.list[1] + layout.list[3] / 2.0 - 4.0,
    ];
    let message = match status {
        Status::None => Text::literal(""),
        Status::Added => text::tr0("gui.added", "Waypoint saved."),
        Status::LevelSaved => text::tr0("gui.level_saved", "Level saved. Pick it in the list."),
        Status::Removed => text::tr0("gui.removed", "Row deleted."),
        Status::Full => text::tr0("gui.full", "The list is full."),
        Status::NoName => text::tr0("gui.no_name", "Write a name first."),
        Status::NothingSelected => text::tr0("gui.nothing", "Tap a row first."),
        Status::Saved => text::tr0("gui.slice_set", "Slice set."),
        Status::MapOn => text::tr0("gui.on", "Map: on"),
        Status::MapOff => text::tr0("gui.off", "Map: off"),
    };
    // One group: a refusal anywhere drops the whole panel decoration rather than half of it.
    let _ = event.draw.draw_gui(&mut |canvas| {
        let title = text::tr0("gui.title", "Atlas Map — Waypoints");
        canvas.text(&title, layout.title, TITLE, true)?;
        canvas.text(&pinned, pinned_at, MUTED, false)?;
        if empty {
            let notice = text::tr0("gui.empty", "No points yet: name one and tap Add here.");
            canvas.text(&notice, hint_at, MUTED, false)?;
        }
        canvas.text(&message, layout.status, ACCENT, false)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Core {
        let mut core = Core {
            dimension: "d".into(),
            ..Core::default()
        };
        assert!(core.book.save_level("d", "Cave", -20));
        assert!(core.book.insert(
            "d",
            crate::waypoints::Waypoint {
                x: 1,
                y: 2,
                z: 3,
                name: "Base".into(),
                argb: 0xFF_FF_FF_FF,
            }
        ));
        core
    }

    #[test]
    fn levels_come_before_waypoints() {
        let rows = rows(&sample());
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].level, Some(-20));
        assert_eq!(rows[1].waypoint.as_deref(), Some("Base"));
    }

    #[test]
    fn a_selection_follows_its_row_when_another_is_inserted_above_it() {
        let mut core = sample();
        // Waypoints are listed by name, so "Base" is row 1 until "Aaa" arrives in front of it.
        let key = rows(&core)[1].key();
        assert_eq!(key, Key::Point("Base".into()));
        assert!(core.book.insert(
            "d",
            crate::waypoints::Waypoint {
                x: 9,
                y: 9,
                z: 9,
                name: "Aaa".into(),
                argb: 0xFF_FF_FF_FF,
            }
        ));
        let moved = rows(&core).iter().position(|row| row.key() == key);
        assert_eq!(moved, Some(2), "the row moved from 1 to 2, and the key still finds it");
        assert_eq!(rows(&core)[1].waypoint.as_deref(), Some("Aaa"));
    }

    #[test]
    fn the_layout_stays_inside_the_screen() {
        for (width, height) in [(320.0, 240.0), (240.0, 320.0), (420.0, 260.0)] {
            let layout = Layout::new([0.0, 0.0, width, height]);
            assert!(layout.panel[0] >= 0.0, "{width}x{height}");
            assert!(layout.panel[0] + layout.panel[2] <= width + 0.01, "{width}x{height}");
            assert!(layout.panel[1] + layout.panel[3] <= height + 0.01, "{width}x{height}");
            for button in layout.buttons {
                assert!(button[0] >= layout.panel[0]);
                assert!(button[0] + button[2] <= layout.panel[0] + layout.panel[2] + 0.01);
            }
        }
    }

    #[test]
    fn long_labels_are_trimmed_to_the_panel() {
        let line = "● a very long waypoint name that would spill   1234 64 -987";
        let fitted = trim(line, 160.0);
        assert!(fitted.chars().count() < line.chars().count());
        assert!(fitted.ends_with('…'));
        assert_eq!(trim("● Base   1 2 3", 300.0), "● Base   1 2 3");
    }
}

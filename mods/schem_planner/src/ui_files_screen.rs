//! The schematic picker: every file on the phone, as a tappable row inside the panel.
//!
//! Loading used to mean typing `/schem load <file>`, which meant remembering a name and a folder.
//! `/schemlocal` already printed the files as chat buttons, but chat is a page that scrolls away;
//! this is the same list as a screen, so a phone player picks a schematic with a thumb.
//!
//! The screen is deliberately dumb: it draws a name and a size, and it sends one command when a
//! row is tapped. Every decision about *what* a file is lives in `session::list_files`, which is
//! already tested and already refuses symlinks, directories and anything the loader would reject.
//! That keeps this file to the two things only a screen does: pixels and presses.

use std::cell::RefCell;
use std::collections::HashMap;

use mod_api::client::widgets::{ScreenWidget, ScreenWidgets};
use mod_api::ScreenView;
use mod_api::{
    ClientHost, DrawContext, GuiCanvas, GuiDrawError, Identifier, ItemIdLookup, ItemKey, ItemStack,
    Text,
};

use crate::session::{FileEntry, schematics_dir};
use schem_core::plan::quote_arg;
use crate::text::{s, ui, ui_args};
use crate::ui_paint::{
    CARD, CARD_HOVER, HEADER, INK, INK_DIM, Hit, Op, PANEL_BOTTOM, PANEL_TOP, Rect, inside,
};

/// The screen's id, which the dashboard row opens.
pub const SCREEN_ID: &str = "schem_planner_files";

/// How many files one page shows. A phone panel is short and a schematic name is long.
pub const PER_PAGE: usize = 7;
/// One row's height, in GUI pixels.
pub const ROW_H: f32 = 18.0;
/// The gap between rows.
pub const GAP: f32 = 1.0;
/// The icon at the left of a row.
pub const ICON: f32 = 16.0;

const HEADER_H: f32 = 24.0;
const FOOTER_H: f32 = 20.0;
const PAD: f32 = 8.0;
const MAX_PANEL_W: f32 = 236.0;
const MIN_PANEL_W: f32 = 176.0;

const BEVEL_LIGHT: u32 = 0xFF_E8_DC_C4;
const BEVEL_DARK: u32 = 0xFF_1A_15_11;
const ROW_DONE: u32 = 0xFF_44_5A_40;
const ROW_DONE_ALT: u32 = 0xFF_3C_50_39;
const DONE_BG: u32 = 0xFF_6E_5F_4C;
const SCREEN_SCRIM: u32 = 0xC0_10_10_10;

/// The four one-pixel edges of `rect`, top-right-bottom-left. The panel's own `ring` is private
/// to `ui_paint`, and this screen needs the edges only to outline its own bars.
pub fn edges(rect: Rect) -> [Rect; 4] {
    [
        [rect[0], rect[1], rect[2], 1.0],
        [rect[0] + rect[2] - 1.0, rect[1], 1.0, rect[3]],
        [rect[0], rect[1] + rect[3] - 1.0, rect[2], 1.0],
        [rect[0], rect[1], 1.0, rect[3]],
    ]
}

/// What a press does on the real host.
pub trait FileActions: Send {
    /// Load the file named `name` (`/schem load <name>`), or open it client-side.
    fn open(&mut self, host: &mut dyn ClientHost, name: &str);
    /// Close the screen.
    fn close(&mut self, host: &mut dyn ClientHost);
}

/// The real actions: send the command, then close so the panel is not left covering the ghost.
struct FilesSend {
    integrated_owner: bool,
}

fn load_line(server_placement: bool, name: &str) -> String {
    let command = if server_placement { "/schem load" } else { "/schemlocal load" };
    format!("{command} {}", quote_arg(name))
}

impl FileActions for FilesSend {
    fn open(&mut self, host: &mut dyn ClientHost, name: &str) {
        let line = load_line(
            self.integrated_owner
                || host.has_channel(&crate::holo::payload_id())
                || host.has_channel(&crate::easy_place::payload_id()),
            name,
        );
        host.close_screen();
        let _ = host.send_chat(&line);
    }

    fn close(&mut self, host: &mut dyn ClientHost) {
        host.close_screen();
    }
}

/// The panel's geometry for one window.
#[derive(Clone, Debug)]
pub struct Layout {
    /// The panel, `[x, y, w, h]`.
    pub panel: Rect,
    /// The header strip, where the count goes.
    pub header: Rect,
    /// One rect per visible file row.
    pub rows: Vec<Rect>,
    /// The Done bar.
    pub done: Rect,
    /// The previous-page arrow.
    pub prev: Rect,
    /// The next-page arrow.
    pub next: Rect,
}

impl Layout {
    /// Lay the panel out for `width` by `height` GUI pixels.
    pub fn for_window(width: f32, height: f32) -> Self {
        let full_h = PER_PAGE as f32 * ROW_H + (PER_PAGE - 1) as f32 * GAP;
        let natural = HEADER_H + PAD + full_h + PAD + FOOTER_H;
        let room_w = (width - PAD * 2.0).max(0.0);
        let panel_w = room_w.clamp(MIN_PANEL_W.min(room_w), MAX_PANEL_W).min(width);
        let panel_h = natural.min((height - PAD).max(0.0));
        let panel = [
            ((width - panel_w) / 2.0).max(0.0),
            ((height - panel_h) / 2.0).max(0.0),
            panel_w,
            panel_h,
        ];
        let header = [panel[0], panel[1], panel[2], HEADER_H.min(panel[3])];

        let list_x = panel[0] + PAD;
        let list_w = (panel[2] - PAD * 2.0).max(0.0);
        let list_y = panel[1] + HEADER_H + PAD;
        let done_h = (FOOTER_H - 4.0).clamp(12.0, 20.0);
        let done_y = panel[1] + panel[3] - FOOTER_H + 2.0;
        let room_for_rows = (done_y - GAP - list_y).max(0.0);
        let visible = (((room_for_rows + GAP) / (ROW_H + GAP)).floor() as usize).min(PER_PAGE);
        let mut rows = Vec::with_capacity(visible);
        for index in 0..visible {
            rows.push([
                list_x,
                list_y + index as f32 * (ROW_H + GAP),
                list_w,
                ROW_H,
            ]);
        }
        let done_w = (panel[2] - PAD * 2.0).clamp(60.0, 120.0);
        let done = [
            panel[0] + (panel[2] - done_w) / 2.0,
            done_y,
            done_w,
            done_h,
        ];
        let arrow = done_h.max(12.0);
        let prev = [list_x, done_y, arrow, done_h];
        let next = [list_x + list_w - arrow, done_y, arrow, done_h];
        Self {
            panel,
            header,
            rows,
            done,
            prev,
            next,
        }
    }

    /// What a press at `at` landed on.
    pub fn hit(&self, at: [f32; 2]) -> Option<Hit> {
        for (index, rect) in self.rows.iter().enumerate() {
            if inside(*rect, at) {
                return Some(Hit::Material(index));
            }
        }
        if inside(self.prev, at) {
            return Some(Hit::Page(false));
        }
        if inside(self.next, at) {
            return Some(Hit::Page(true));
        }
        if inside(self.done, at) {
            return Some(Hit::Done);
        }
        None
    }
}

/// The page actually on show, clamped against the list as it is right now.
#[cfg(test)]
pub fn shown_page(len: usize, page: usize) -> usize {
    let pages = len.div_ceil(PER_PAGE).max(1);
    page.min(pages - 1)
}

/// The widget the screen mounts.
pub struct FilesScreen {
    layout: Layout,
    files: Vec<FileEntry>,
    actions: Box<dyn FileActions>,
    window: [f32; 2],
    page: usize,
    /// Icons already resolved, so a frame does not re-parse the same names.
    stacks: RefCell<HashMap<String, Option<ItemKey>>>,
}

impl FilesScreen {
    /// A screen for `files`, with the actions a press runs.
    pub fn new(layout: Layout, files: Vec<FileEntry>, actions: Box<dyn FileActions>) -> Self {
        Self {
            layout,
            files,
            actions,
            window: [0.0; 2],
            page: 0,
            stacks: RefCell::new(HashMap::new()),
        }
    }

    /// The files on the page on show.
    fn page_size(&self) -> usize {
        self.layout.rows.len().max(1)
    }

    fn page_count(&self) -> usize {
        self.files.len().div_ceil(self.page_size()).max(1)
    }

    fn current_page(&self) -> usize {
        self.page.min(self.page_count() - 1)
    }

    fn page_slice(&self) -> &[FileEntry] {
        let start = self.current_page() * self.page_size();
        let end = (start + self.page_size()).min(self.files.len());
        &self.files[start..end]
    }

    /// A file's own icon: the game's chest, because a schematic is a box of blocks.
    ///
    /// Resolved once per screen and cached: `ItemIdLookup` walks the item registry, and doing that
    /// for seven rows on every frame is a phone spending its budget on a picture that never
    /// changes.
    fn key_for(&self, host: &dyn ClientHost, id: &str) -> Option<ItemKey> {
        if let Some(cached) = self.stacks.borrow().get(id) {
            return *cached;
        }
        let key = Identifier::parse(id)
            .ok()
            .and_then(|ident| ItemIdLookup::item_key_of(host, &ident));
        self.stacks.borrow_mut().insert(id.to_string(), key);
        key
    }

    /// The display list for this frame.
    fn paint(&self, window: [f32; 2], pointer: [f32; 2]) -> Vec<Op> {
        let mut ops = Vec::with_capacity(16 + self.layout.rows.len() * 8);
        ops.push(Op::Fill([0.0, 0.0, window[0], window[1]], SCREEN_SCRIM));
        ops.push(Op::Fill(
            [
                self.layout.panel[0] + 2.0,
                self.layout.panel[1] + 2.0,
                self.layout.panel[2],
                self.layout.panel[3],
            ],
            0x60_00_00_00,
        ));
        ops.push(Op::Surface {
            rect: self.layout.panel,
            top: PANEL_TOP,
            bottom: PANEL_BOTTOM,
        });
        let p = self.layout.panel;
        for edge in [
            [p[0], p[1], p[2], 1.0],
            [p[0], p[1], 1.0, p[3]],
        ] {
            ops.push(Op::Fill(edge, BEVEL_LIGHT));
        }
        for edge in [
            [p[0], p[1] + p[3] - 1.0, p[2], 1.0],
            [p[0] + p[2] - 1.0, p[1], 1.0, p[3]],
        ] {
            ops.push(Op::Fill(edge, BEVEL_DARK));
        }
        ops.push(Op::Fill(self.layout.header, HEADER));

        let hover = self.layout.hit(pointer);
        let page_files = self.page_slice();
        for (index, rect) in self.layout.rows.iter().enumerate() {
            if page_files.get(index).is_none() {
                continue;
            }
            let lit = hover == Some(Hit::Material(index));
            let body = match (lit, index % 2 == 1) {
                (true, _) => CARD_HOVER,
                (false, false) => ROW_DONE,
                (false, true) => ROW_DONE_ALT,
            };
            ops.push(Op::Surface {
                rect: *rect,
                top: body,
                bottom: crate::ui_glass::lerp_argb(body, 0xFF_00_00_00, 0.10),
            });
            ops.push(Op::Fill([rect[0], rect[1], rect[2], 1.0], BEVEL_DARK));
            ops.push(Op::Fill([rect[0], rect[1], 1.0, rect[3]], BEVEL_DARK));
        }
        for (rect, hot) in [
            (self.layout.prev, hover == Some(Hit::Page(false))),
            (self.layout.next, hover == Some(Hit::Page(true))),
        ] {
            ops.push(Op::Surface {
                rect,
                top: if hot { CARD_HOVER } else { CARD },
                bottom: crate::ui_glass::lerp_argb(
                    if hot { CARD_HOVER } else { CARD },
                    0xFF_00_00_00,
                    0.15,
                ),
            });
            for edge in edges(rect) {
                ops.push(Op::Fill(edge, BEVEL_DARK));
            }
        }
        let done_lit = hover == Some(Hit::Done);
        ops.push(Op::Surface {
            rect: self.layout.done,
            top: if done_lit { 0xFF_8A_A8_7A } else { DONE_BG },
            bottom: if done_lit { 0xFF_62_7A_55 } else { 0xFF_4E_43_35 },
        });
        if done_lit {
            for edge in edges(self.layout.done) {
                ops.push(Op::Fill(edge, 0xFF_FF_FF_FF));
            }
        }
        ops.push(Op::Text {
            text: Box::new(Text::translate("gui.done", Vec::new())),
            at: [
                self.layout.done[0] + 6.0,
                self.layout.done[1] + (self.layout.done[3] - 8.0) / 2.0,
            ],
            colour: INK,
            shadow: true,
        });

        let header_line = if self.files.is_empty() {
            ui(
                "schem_planner.ui.files_empty",
                "No files in config/schematics yet",
            )
        } else {
            ui_args(
                "schem_planner.ui.files_header",
                "%s file(s), page %s of %s",
                vec![
                    s(self.files.len()),
                    s(self.current_page() + 1),
                    s(self.page_count()),
                ],
            )
        };
        ops.push(Op::Text {
            text: Box::new(header_line),
            at: [self.layout.header[0] + 6.0, self.layout.header[1] + 8.0],
            colour: INK,
            shadow: true,
        });

        for (index, rect) in self.layout.rows.iter().enumerate() {
            let Some(file) = page_files.get(index) else {
                continue;
            };
            let name_x = rect[0] + ICON + 6.0;
            ops.push(Op::Text {
                text: Box::new(Text::literal(file.name.clone())),
                at: [name_x, rect[1] + (rect[3] - 8.0) / 2.0],
                colour: INK,
                shadow: true,
            });
            // The size is what tells two builds apart when the names are close, and it is the
            // only hint a player has that a file is a 40-block hut or a 400,000-block cathedral.
            let size = size_label(file.size);
            let badge_x =
                (rect[0] + rect[2] - 6.0 - size.chars().count() as f32 * 5.0).max(name_x);
            ops.push(Op::Text {
                text: Box::new(Text::literal(size)),
                at: [badge_x, rect[1] + (rect[3] - 8.0) / 2.0],
                colour: INK_DIM,
                shadow: true,
            });
        }

        for (rect, glyph) in [(self.layout.prev, "<"), (self.layout.next, ">")] {
            ops.push(Op::Text {
                text: Box::new(Text::literal(glyph)),
                at: [rect[0] + (rect[2] - 5.0) / 2.0, rect[1] + (rect[3] - 8.0) / 2.0],
                colour: INK,
                shadow: true,
            });
        }
        ops
    }

    /// Draw the row icons: the game's own item renderer, so nothing here is a new picture.
    fn paint_icons(
        &self,
        canvas: &mut dyn GuiCanvas,
        host: &dyn ClientHost,
    ) -> Result<(), GuiDrawError> {
        let page_files = self.page_slice();
        for (index, rect) in self.layout.rows.iter().enumerate() {
            if page_files.get(index).is_none() {
                continue;
            }
            let Some(key) = self.key_for(host, "minecraft:chest") else {
                continue;
            };
            let stack = ItemStack::of(key);
            let at = [rect[0] + 2.0, rect[1] + (rect[3] - ICON) / 2.0];
            let _ = canvas.item(&stack, at, 0);
        }
        Ok(())
    }
}

/// A file size as a short label: `12K`, `1.4M`, `812B`.
pub fn size_label(bytes: u64) -> String {
    if bytes >= 1024 * 1024 {
        format!("{:.1}M", bytes as f64 / (1024.0 * 1024.0))
    } else if bytes >= 1024 {
        format!("{}K", bytes / 1024)
    } else {
        format!("{bytes}B")
    }
}

impl ScreenWidget for FilesScreen {
    fn bounds(&self) -> [f32; 4] {
        self.layout.panel
    }

    fn active(&self) -> bool {
        true
    }

    fn render(
        &mut self,
        host: &dyn ClientHost,
        draw: &mut dyn DrawContext,
        mouse: [f32; 2],
        _hovered: bool,
        _focused: bool,
        _partial_tick: f32,
    ) {
        let window = draw.size();
        if window != self.window {
            self.window = window;
            self.layout = Layout::for_window(window[0], window[1]);
        }
        let ops = self.paint(window, mouse);
        let _ = draw.draw_gui(&mut |canvas| {
            for op in &ops {
                match op {
                    Op::Fill(rect, colour) => {
                        let _ = canvas.fill(*rect, *colour);
                    }
                    Op::Gradient(rect, top, bottom) | Op::Surface { rect, top, bottom } => {
                        let _ = canvas.fill_gradient(*rect, *top, *bottom);
                    }
                    Op::Text {
                        text,
                        at,
                        colour,
                        shadow,
                    } => {
                        let _ = canvas.text(text.as_ref(), *at, *colour, *shadow);
                    }
                    Op::Icon { .. } => {}
                }
            }
            self.paint_icons(canvas, host)
        });
    }

    fn mouse_clicked(
        &mut self,
        host: &mut dyn ClientHost,
        mouse: [f32; 2],
        button: i32,
        _modifiers: u32,
        _double_click: bool,
    ) -> bool {
        if button != 0 {
            return false;
        }
        match self.layout.hit(mouse) {
            Some(Hit::Material(index)) => {
                let page = self.current_page();
                let start = page * self.page_size();
                let Some(file) = self.files.get(start + index) else {
                    return false;
                };
                let name = file.name.clone();
                self.actions.open(host, &name);
                true
            }
            Some(Hit::Page(next)) => {
                let pages = self.page_count();
                let current = self.current_page();
                self.page = if next {
                    (current + 1).min(pages - 1)
                } else {
                    current.saturating_sub(1)
                };
                true
            }
            Some(Hit::Done) => {
                self.actions.close(host);
                true
            }
            _ => false,
        }
    }
}

/// Mounts the picker. Called from `screen_init_post`, for this mod's screen only.
pub fn mount(shared: &crate::Shared, host: &dyn ClientHost, screen: &ScreenView<'_>, widgets: &mut dyn ScreenWidgets) {
    if screen.mod_screen != Some(SCREEN_ID) {
        return;
    }
    let layout = Layout::for_window(screen.rect[2], screen.rect[3]);
    let files = crate::session::list_files(&schematics_dir(host));
    widgets.add_widget(Box::new(FilesScreen::new(
        layout,
        files,
        Box::new(FilesSend { integrated_owner: shared.is_integrated_owner(host) }),
    )));
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHONE: [f32; 2] = [360.0, 180.0];

    fn entry(name: &str, size: u64) -> FileEntry {
        FileEntry {
            name: name.to_string(),
            size,
        }
    }

    #[test]
    fn the_panel_never_leaves_the_window() {
        let layout = Layout::for_window(PHONE[0], PHONE[1]);
        assert!(layout.panel[1] >= 0.0);
        assert!(layout.panel[1] + layout.panel[3] <= PHONE[1] + 0.01);
        assert!(layout.panel[0] + layout.panel[2] <= PHONE[0] + 0.01);
    }

    #[test]
    fn rows_never_reach_the_done_bar() {
        for (w, h) in [(320.0, 140.0), (360.0, 180.0), (400.0, 400.0), (854.0, 480.0)] {
            let layout = Layout::for_window(w, h);
            for row in &layout.rows {
                assert!(
                    row[1] + row[3] <= layout.done[1] + 0.01,
                    "{w}x{h}: a row runs into Done"
                );
            }
        }
    }

    #[test]
    fn the_arrows_do_not_swallow_done() {
        let layout = Layout::for_window(320.0, 160.0);
        assert!(layout.prev[0] + layout.prev[2] <= layout.done[0] + 0.01);
        assert!(layout.done[0] + layout.done[2] <= layout.next[0] + 0.01);
    }

    #[test]
    fn a_page_past_the_end_lands_on_the_last_page() {
        assert_eq!(shown_page(0, 0), 0);
        assert_eq!(shown_page(20, 99), 2, "twenty rows are three pages of seven");
        assert_eq!(shown_page(8, 1), 1);
    }

    #[test]
    fn the_tail_page_holds_only_what_is_left() {
        let layout = Layout::for_window(400.0, 400.0);
        assert_eq!(layout.rows.len(), PER_PAGE);
        assert_eq!(shown_page(PER_PAGE + 2, 99), 1);
    }

    #[test]
    fn a_row_is_pressable_at_its_centre() {
        let layout = Layout::for_window(400.0, 400.0);
        for (index, rect) in layout.rows.iter().enumerate() {
            let centre = [rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0];
            assert_eq!(layout.hit(centre), Some(Hit::Material(index)));
        }
    }

    #[test]
    fn the_done_bar_and_arrows_are_pressable() {
        let layout = Layout::for_window(PHONE[0], PHONE[1]);
        let done = [
            layout.done[0] + layout.done[2] / 2.0,
            layout.done[1] + layout.done[3] / 2.0,
        ];
        assert_eq!(layout.hit(done), Some(Hit::Done));
        let prev = [
            layout.prev[0] + layout.prev[2] / 2.0,
            layout.prev[1] + layout.prev[3] / 2.0,
        ];
        assert_eq!(layout.hit(prev), Some(Hit::Page(false)));
    }

    #[test]
    fn a_tiny_window_lays_out_without_panicking() {
        for (w, h) in [(40.0, 30.0), (1.0, 1.0), (360.0, 100.0)] {
            let layout = Layout::for_window(w, h);
            assert!(layout.panel[2] >= 0.0 && layout.panel[3] >= 0.0);
        }
    }

    #[test]
    fn picker_keeps_server_placement_and_local_preview_distinct() {
        assert_eq!(load_line(true, "My Build.litematic"), "/schem load \"My Build.litematic\"");
        assert_eq!(load_line(false, "My Build.litematic"), "/schemlocal load \"My Build.litematic\"");
    }

    #[test]
    fn a_row_maps_to_the_file_on_the_page_on_show() {
        let files: Vec<FileEntry> = (0..PER_PAGE + 3)
            .map(|index| entry(&format!("f{index}"), 1024))
            .collect();
        let mut screen = FilesScreen::new(Layout::for_window(360.0, 100.0), files, Box::new(FilesSend { integrated_owner: false }));
        let visible = screen.layout.rows.len();
        assert!(visible > 0 && visible < PER_PAGE);
        let mut seen = Vec::new();
        for page in 0..screen.page_count() {
            screen.page = page;
            seen.extend(screen.page_slice().iter().map(|file| file.name.clone()));
        }
        assert_eq!(seen, screen.files.iter().map(|file| file.name.clone()).collect::<Vec<_>>());
    }

    #[test]
    fn an_empty_folder_still_draws_a_panel_with_done() {
        let layout = Layout::for_window(PHONE[0], PHONE[1]);
        // Nothing to tap in the list, but the way out must always be there.
        assert_eq!(shown_page(0, 0), 0);
        let done = [
            layout.done[0] + layout.done[2] / 2.0,
            layout.done[1] + layout.done[3] / 2.0,
        ];
        assert_eq!(layout.hit(done), Some(Hit::Done));
    }

    #[test]
    fn sizes_read_as_a_phone_glance_not_a_byte_count() {
        assert_eq!(size_label(812), "812B");
        assert_eq!(size_label(4096), "4K");
        assert_eq!(size_label(1024 * 1024 * 3 / 2), "1.5M");
    }
}

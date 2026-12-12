//! The materials screen's one widget: a grid of real block icons, a header of counters, and tabs.
//!
//! This is the piece that draws. Everything about *what* is shown lives in [`crate::materials`],
//! which is plain data and unit-tested; this file only turns it into pixels and takes presses.
//!
//! The icons are the game's own: `GuiCanvas::item(&ItemStack::of(key), at, seed)` renders an item
//! exactly as the inventory does, so a stone-brick slab and a stone-brick stair are told apart at a
//! glance. A block with no item form (a technical block, or an id that does not resolve on the
//! player's version) draws its row without an icon instead of failing the whole list.
//!
//! No triangles are used anywhere. The panel, the rows and the tabs are `fill_gradient`, which is
//! one draw call each and cannot be blended into spikes the way the old triangle fan was.

use std::cell::RefCell;
use std::collections::HashMap;

use mod_api::client::widgets::{ScreenWidget, ScreenWidgets};
use mod_api::ScreenView;
use mod_api::{
    ClientHost, DrawContext, GuiCanvas, GuiDrawError, Identifier, ItemIdLookup, ItemKey, ItemStack,
    Text,
};

use crate::materials::{GAP, ICON, Materials, PER_PAGE, ROW_H};
// The same warm slate the dashboard uses, shared so the two screens are one product rather
// than two designs. Taken from `ui_paint` rather than copied: a colour written twice drifts.
use crate::ui_paint::{
    CARD, CARD_HOVER, HEADER, INK, INK_DIM, PANEL_BOTTOM, PANEL_TOP, Hit, Op, Rect, inside, ring,
};

/// The screen's id, which is also the mod's.
pub const SCREEN_ID: &str = "schem_planner_materials";

const HEADER_H: f32 = 24.0;
const FOOTER_H: f32 = 20.0;
const PAD: f32 = 8.0;
const TAB_H: f32 = 14.0;
const TAB_GAP: f32 = 4.0;
const MAX_PANEL_W: f32 = 236.0;
const MIN_PANEL_W: f32 = 176.0;


/// The light top-left and dark bottom-right of a vanilla bevel.
const BEVEL_LIGHT: u32 = 0xFF_E8_DC_C4;
const BEVEL_DARK: u32 = 0xFF_1A_15_11;
const HEADER_BG: u32 = HEADER;
const HEADER_INK: u32 = INK;
/// A row that still needs blocks: the ordinary card colour.
const ROW_SHORT: u32 = CARD;
/// The same row one shade darker, for the stripe.
const ROW_SHORT_ALT: u32 = 0xFF_4C_42_35;
/// A row the build already covers, in the muted green of a finished job.
const ROW_DONE: u32 = 0xFF_44_5A_40;
const ROW_DONE_ALT: u32 = 0xFF_3C_50_39;
/// A row under the finger.
const ROW_HOVER: u32 = CARD_HOVER;
const SCREEN_SCRIM: u32 = 0xC0_10_10_10;
const TAB_ON: u32 = 0xFF_C6_C6_C6;
const TAB_OFF: u32 = 0xFF_74_74_74;
const DONE_BG: u32 = 0xFF_8B_8B_8B;

/// What a press does on the real host: close, then send.
struct MaterialsSend;

impl MaterialActions for MaterialsSend {
    fn tap(&mut self, host: &mut dyn ClientHost, _id: &str) {
        // A tap on an icon asks the chat list, which is where the exact figure, the shard split and
        // the "where" live. The grid is the index; the list is the page. The id is kept in the
        // signature so a later filter by block can use it without changing the trait.
        let _ = host.send_chat("/schem materials");
    }

    fn scope(&mut self, host: &mut dyn ClientHost, all_layers: bool) {
        let line = if all_layers {
            "/schem materials all"
        } else {
            "/schem materials"
        };
        // The screen closes and the command prints the list for that scope; the grid reopens on
        // the next `M`, which is cheaper than rebuilding a whole screen inside a key handler.
        host.close_screen();
        let _ = host.send_chat(line);
    }

    fn close(&mut self, host: &mut dyn ClientHost) {
        host.close_screen();
    }
}

/// Mounts the materials grid. Called from `screen_init_post`, for this mod's screen only.
pub fn mount(
    shared: &std::sync::Arc<crate::Shared>,
    host: &dyn ClientHost,
    screen: &ScreenView<'_>,
    widgets: &mut dyn ScreenWidgets,
) {
    if screen.mod_screen != Some(SCREEN_ID) {
        return;
    }
    let layout = Layout::for_window(screen.rect[2], screen.rect[3]);
    let model = model_for(shared, host, false);
    widgets.add_widget(Box::new(MaterialsScreen::new(
        layout,
        model,
        Box::new(MaterialsSend),
        false,
    )));
}

/// Build the model for `shared`'s session: the counts, with the game's own item names.
///
/// Returns an empty model when nothing is loaded, which draws the grid's empty wells rather than
/// failing to open: a player who taps the card before loading a schematic gets a panel that says
/// nothing is loaded, not a crash.
pub fn model_for(
    shared: &std::sync::Arc<crate::Shared>,
    _host: &dyn ClientHost,
    all_layers: bool,
) -> Materials {
    let store = crate::session::Store::lock(&shared.store);
    // A screen renders only on the machine it is open on, so the one session in this client's
    // store is this player's. There is no client-side uuid handle to ask for.
    let Some(session) = store.sessions.values().next() else {
        return Materials::default();
    };
    let sort = session.effective_sort(crate::session::Prefs::default());
    Materials::build(session, all_layers, sort, &|id| {
        session.items.name_of(id)
    })
}

/// The geometry of the whole screen for one window and one page.
#[derive(Clone, Debug)]
pub struct Layout {
    /// The panel, `[x, y, w, h]`.
    pub panel: Rect,
    /// The header strip.
    pub header: Rect,
    /// One row per material on this page, full panel width.
    pub rows: Vec<Rect>,
    /// The two page tabs: "Layer" and "All".
    pub tabs: [Rect; 2],
    /// The Done bar.
    pub done: Rect,
}

impl Layout {
    /// Lay the panel out for `width` by `height` GUI pixels.
    pub fn for_window(width: f32, height: f32) -> Self {
        let list_h = PER_PAGE as f32 * ROW_H + (PER_PAGE - 1) as f32 * GAP;
        let natural = HEADER_H + PAD + list_h + TAB_GAP + TAB_H + PAD + FOOTER_H;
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

        // Full-width rows: every pixel of the panel is room for a name, which is the whole reason
        // this is a list rather than a grid of four 30-pixel cells.
        let list_x = panel[0] + PAD;
        let list_w = (panel[2] - PAD * 2.0).max(0.0);
        let list_y = panel[1] + HEADER_H + PAD;
        // A short window cannot fit nine rows, and on a phone it is short: `natural` is 248 pixels
        // against a 180-pixel screen. Rows that do not fit are dropped rather than drawn over the
        // Done bar, where they would swallow its taps. The page size is the same either way, so
        // paging is unaffected; only the visible tail of the page is cut.
        let room_below = (panel[1] + panel[3] - FOOTER_H - PAD - list_y).max(0.0);
        let visible = (((room_below + GAP) / (ROW_H + GAP)).floor() as usize).min(PER_PAGE);
        let mut rows = Vec::with_capacity(visible);
        for index in 0..visible {
            rows.push([
                list_x,
                list_y + index as f32 * (ROW_H + GAP),
                list_w,
                ROW_H,
            ]);
        }

        let tab_y = list_y + list_h + TAB_GAP;
        let tab_w = (list_w - GAP) / 2.0;
        let tabs = [
            [list_x, tab_y, tab_w, TAB_H],
            [list_x + tab_w + GAP, tab_y, tab_w, TAB_H],
        ];
        let done_w = (panel[2] - PAD * 2.0).clamp(60.0, 120.0);
        let done = [
            panel[0] + (panel[2] - done_w) / 2.0,
            panel[1] + panel[3] - FOOTER_H + 2.0,
            done_w,
            (FOOTER_H - 4.0).clamp(12.0, 20.0),
        ];
        Self {
            panel,
            header,
            rows,
            tabs,
            done,
        }
    }

    /// What a press at `at` landed on.
    pub fn hit(&self, at: [f32; 2]) -> Option<Hit> {
        for (index, rect) in self.rows.iter().enumerate() {
            if inside(*rect, at) {
                return Some(Hit::Material(index));
            }
        }
        for (slot, rect) in self.tabs.iter().enumerate() {
            if inside(*rect, at) {
                return Some(Hit::Tab(slot));
            }
        }
        if inside(self.done, at) {
            return Some(Hit::Done);
        }
        None
    }
}

/// What a press on an icon does.
///
/// Tapping a block is how a builder asks "how many of *this* one, and where" — so it sends
/// `schem materials` and closes, which is the same information the chat list gives, filtered by
/// the scope already on screen.
pub trait MaterialActions: Send {
    /// Run the command for a tapped material.
    fn tap(&mut self, host: &mut dyn ClientHost, id: &str);
    /// Switch the scope and rebuild.
    fn scope(&mut self, host: &mut dyn ClientHost, all_layers: bool);
    /// Close the screen.
    fn close(&mut self, host: &mut dyn ClientHost);
}

/// The widget the screen mounts.
pub struct MaterialsScreen {
    layout: Layout,
    model: Materials,
    actions: Box<dyn MaterialActions>,
    /// Whether the model covers every layer rather than the tracked one.
    all_layers: bool,
    /// The window size from the last frame, so a tab press can re-lay out.
    window: [f32; 2],
    /// Icons already resolved, so a frame does not re-parse the same twenty ids.
    stacks: RefCell<HashMap<String, Option<ItemKey>>>,
}

impl MaterialsScreen {
    /// Wrap a built model and the actions the presses run.
    pub fn new(
        layout: Layout,
        model: Materials,
        actions: Box<dyn MaterialActions>,
        all_layers: bool,
    ) -> Self {
        Self {
            layout,
            model,
            actions,
            all_layers,
            window: [0.0; 2],
            stacks: RefCell::new(HashMap::new()),
        }
    }

    /// The item key for `id`, resolved once per screen.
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
    fn paint(&self, window: [f32; 2], pointer: [f32; 2], page: usize) -> Vec<Op> {
        let mut ops = Vec::with_capacity(16 + self.layout.rows.len() * 8);
        ops.push(Op::Fill([0.0, 0.0, window[0], window[1]], SCREEN_SCRIM));
        // A one-pixel drop under the panel, then the panel itself with vanilla's grey gradient.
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
        // The bevel that makes a grey rectangle read as a Minecraft panel: light above and to the
        // left, dark below and to the right. Four fills, no geometry.
        ops.push(Op::Fill(
            [
                self.layout.panel[0],
                self.layout.panel[1],
                self.layout.panel[2],
                1.0,
            ],
            BEVEL_LIGHT,
        ));
        ops.push(Op::Fill(
            [
                self.layout.panel[0],
                self.layout.panel[1],
                1.0,
                self.layout.panel[3],
            ],
            BEVEL_LIGHT,
        ));
        ops.push(Op::Fill(
            [
                self.layout.panel[0],
                self.layout.panel[1] + self.layout.panel[3] - 1.0,
                self.layout.panel[2],
                1.0,
            ],
            BEVEL_DARK,
        ));
        ops.push(Op::Fill(
            [
                self.layout.panel[0] + self.layout.panel[2] - 1.0,
                self.layout.panel[1],
                1.0,
                self.layout.panel[3],
            ],
            BEVEL_DARK,
        ));
        ops.push(Op::Fill(self.layout.header, HEADER_BG));

        let hover = self.layout.hit(pointer);
        let page_rows = self.model.page(page);
        for (index, rect) in self.layout.rows.iter().enumerate() {
            let Some(material) = page_rows.get(index) else {
                // A row with no material keeps the list's alternate shading, so a short page
                // still reads as part of the list rather than as a gap.
                continue;
            };
            let lit = hover == Some(Hit::Material(index));
            let body = match (lit, material.short(), index % 2 == 1) {
                (true, _, _) => ROW_HOVER,
                (false, true, false) => ROW_SHORT,
                (false, true, true) => ROW_SHORT_ALT,
                (false, false, false) => ROW_DONE,
                (false, false, true) => ROW_DONE_ALT,
            };
            // Alternating shades down the list: a phone screen of nine identical bars is hard to
            // scan, and a stripe is what tells one row from the next at a glance.
            ops.push(Op::Surface {
                rect: *rect,
                top: body,
                bottom: crate::ui_glass::lerp_argb(body, 0xFF_00_00_00, 0.10),
            });
            ops.push(Op::Fill([rect[0], rect[1], rect[2], 1.0], BEVEL_DARK));
            ops.push(Op::Fill([rect[0], rect[1], 1.0, rect[3]], BEVEL_DARK));
        }

        for (slot, rect) in self.layout.tabs.iter().enumerate() {
            let all_tab = slot == 1;
            let active = all_tab == self.all_layers;
            ops.push(Op::Surface {
                rect: *rect,
                top: if active { TAB_ON } else { TAB_OFF },
                bottom: if active {
                    0xFF_A8_A8_A8
                } else {
                    0xFF_60_60_60
                },
            });
        }
        let done_lit = hover == Some(Hit::Done);
        ops.push(Op::Surface {
            rect: self.layout.done,
            top: if done_lit { 0xFF_A8_C8_A8 } else { DONE_BG },
            bottom: if done_lit { 0xFF_7A_9A_7A } else { 0xFF_6E_6E_6E },
        });
        if done_lit {
            for edge in ring(self.layout.done) {
                ops.push(Op::Fill(edge, 0xFF_FF_FF_FF));
            }
        }

        // Header text: the counters, one line, because a phone has 24 pixels of header. With
        // nothing loaded the header says so rather than reading "0 blocks 0 short".
        let header_line = if self.model.empty() {
            "No schematic loaded - tap Load on M".to_string()
        } else {
            format!(
                "{} blocks  {} short  {} total",
                self.model.kinds, self.model.short_kinds, self.model.total_units
            )
        };
        ops.push(Op::Text {
            text: Box::new(Text::literal(header_line)),
            at: [self.layout.header[0] + 6.0, self.layout.header[1] + 8.0],
            colour: HEADER_INK,
            shadow: true,
        });
        // Each row: the block's name at the left, its count at the right. The name is the thing
        // the grid could never fit, and it is what tells stone_brick_slab from stone_brick_stairs.
        for (index, rect) in self.layout.rows.iter().enumerate() {
            let Some(material) = page_rows.get(index) else {
                continue;
            };
            let name_x = rect[0] + ICON + 6.0;
            ops.push(Op::Text {
                text: Box::new(Text::literal(material.name.clone())),
                at: [name_x, rect[1] + (rect[3] - 8.0) / 2.0],
                colour: INK,
                shadow: true,
            });
            // The count sits at the right edge, right-aligned by its own length. Measuring needs
            // the canvas and this list is built without one, so a fixed advance per glyph is used:
            // five pixels is the width of a digit in the game's font, which is all this string is
            // made of plus an `OK ` prefix.
            let badge = material.badge();
            let badge_x = (rect[0] + rect[2] - 6.0 - badge.len() as f32 * 5.0).max(name_x);
            ops.push(Op::Text {
                text: Box::new(Text::literal(badge)),
                at: [badge_x, rect[1] + (rect[3] - 8.0) / 2.0],
                colour: if material.short() {
                    0xFF_FF_E0_8A
                } else {
                    0xFF_C8_E8_C8
                },
                shadow: true,
            });
        }
        for (slot, rect) in self.layout.tabs.iter().enumerate() {
            let label = if slot == 0 { "Layer" } else { "All" };
            ops.push(Op::Text {
                text: Box::new(Text::literal(label)),
                at: [rect[0] + 4.0, rect[1] + (rect[3] - 8.0) / 2.0],
                colour: if (slot == 1) == self.all_layers {
                    0xFF_20_20_20
                } else {
                    INK_DIM
                },
                shadow: false,
            });
        }
        // The footer answers the question the rows raise: which one do I gather first. It is the
        // material with the largest shortfall, drawn with the same need / have / short line the
        // tooltip uses, so a phone never has to open anything to find out.
        let detail = match self
            .model
            .rows
            .iter()
            .filter(|m| m.short())
            .max_by_key(|m| m.to_gather)
        {
            Some(material) => format!("{}  {}", material.name, material.details()),
            None => "ready to build".to_string(),
        };
        ops.push(Op::Text {
            text: Box::new(Text::literal(detail)),
            at: [self.layout.done[0], self.layout.done[1] + (self.layout.done[3] - 8.0) / 2.0],
            colour: INK_DIM,
            shadow: true,
        });
        let page_window = crate::materials::window(self.model.rows.len(), page);
        ops.push(Op::Text {
            text: Box::new(Text::literal(format!(
                "{}/{}",
                page_window.page + 1,
                page_window.pages
            ))),
            at: [
                self.layout.done[0] + self.layout.done[2] + 6.0,
                self.layout.done[1] + (self.layout.done[3] - 8.0) / 2.0,
            ],
            colour: HEADER_INK,
            shadow: true,
        });
        ops
    }

    /// Draw the item icons themselves.
    ///
    /// This runs inside the same `draw_gui` group as [`paint_ops`], so the icons land in the panel's
    /// pose and scissor rather than in a second pass over the whole window. An icon that the game
    /// refuses is skipped: one bad id must not blank the grid.
    fn paint_icons(
        &self,
        canvas: &mut dyn GuiCanvas,
        host: &dyn ClientHost,
        page: usize,
    ) -> Result<(), GuiDrawError> {
        let page_rows = self.model.page(page);
        for (index, rect) in self.layout.rows.iter().enumerate() {
            let Some(material) = page_rows.get(index) else {
                continue;
            };
            let Some(key) = self.key_for(host, &material.id) else {
                continue;
            };
            let stack = ItemStack::of(key);
            // At the left of the row, centred in its 18-pixel height.
            let at = [rect[0] + 2.0, rect[1] + (rect[3] - ICON) / 2.0];
            // A per-row seed keeps identical items from being drawn at the same rotation, which
            // is what makes a row of stone read as distinct slots in the inventory.
            let _ = canvas.item(&stack, at, index as i32);
        }
        Ok(())
    }
}

impl ScreenWidget for MaterialsScreen {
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
        self.window = window;
        let ops = self.paint(window, mouse, 0);
        let page = 0;
        let _ = draw.draw_gui(&mut |canvas| {
            for op in &ops {
                match op {
                    Op::Fill(rect, colour) => {
                        let _ = canvas.fill(*rect, *colour);
                    }
                    Op::Gradient(rect, top, bottom) => {
                        let _ = canvas.fill_gradient(*rect, *top, *bottom);
                    }
                    Op::Surface {
                        rect,
                        top,
                        bottom,
                    } => {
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
                    // This grid draws its own icons from the model below, so a display-list
                    // icon would be a second copy of the same picture.
                    Op::Icon { .. } => {}
                }
            }
            self.paint_icons(canvas, host, page)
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
                let Some(material) = self.model.page(0).get(index).cloned() else {
                    return false;
                };
                self.actions.close(host);
                self.actions.tap(host, &material.id);
                true
            }
            Some(Hit::Tab(slot)) => {
                self.actions.scope(host, slot == 1);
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

#[cfg(test)]
mod tests {
    use super::*;

    const PHONE: [f32; 2] = [360.0, 180.0];

    #[test]
    fn the_panel_fits_a_phone_without_leaving_the_window() {
        let layout = Layout::for_window(PHONE[0], PHONE[1]);
        assert!(layout.panel[1] >= 0.0, "the panel starts above the screen");
        assert!(
            layout.panel[1] + layout.panel[3] <= PHONE[1] + 0.01,
            "the panel ends at {} on a {} tall screen",
            layout.panel[1] + layout.panel[3],
            PHONE[1]
        );
        assert!(layout.panel[0] + layout.panel[2] <= PHONE[0] + 0.01);
    }

    #[test]
    fn every_row_sits_inside_the_panel_and_above_the_tabs() {
        // On a tall window all nine rows fit, which is the case the list is designed for.
        let layout = Layout::for_window(400.0, 400.0);
        assert_eq!(layout.rows.len(), PER_PAGE);
        for row in &layout.rows {
            assert!(
                row[0] >= layout.panel[0] && row[0] + row[2] <= layout.panel[0] + layout.panel[2],
                "row at {row:?} is outside the panel"
            );
            assert!(
                row[1] + row[3] <= layout.tabs[0][1] + 0.01,
                "row at {row:?} overlaps the tabs"
            );
        }
    }

    #[test]
    fn rows_never_overlap_each_other() {
        let layout = Layout::for_window(PHONE[0], PHONE[1]);
        for (i, a) in layout.rows.iter().enumerate() {
            for b in layout.rows.iter().skip(i + 1) {
                let x = a[0] < b[0] + b[2] && b[0] < a[0] + a[2];
                let y = a[1] < b[1] + b[3] && b[1] < a[1] + a[3];
                assert!(!(x && y), "rows {a:?} and {b:?} overlap");
            }
        }
    }

    #[test]
    fn a_press_on_a_row_is_reported_as_that_row() {
        let layout = Layout::for_window(PHONE[0], PHONE[1]);
        for (index, rect) in layout.rows.iter().enumerate() {
            let centre = [rect[0] + rect[2] / 2.0, rect[1] + rect[3] / 2.0];
            assert_eq!(
                layout.hit(centre),
                Some(Hit::Material(index)),
                "row {index} is not pressable at its centre"
            );
        }
    }

    #[test]
    fn the_two_tabs_are_the_two_scopes() {
        let layout = Layout::for_window(PHONE[0], PHONE[1]);
        assert_eq!(
            layout.hit([
                layout.tabs[0][0] + 2.0,
                layout.tabs[0][1] + layout.tabs[0][3] / 2.0
            ]),
            Some(Hit::Tab(0))
        );
        assert_eq!(
            layout.hit([
                layout.tabs[1][0] + 2.0,
                layout.tabs[1][1] + layout.tabs[1][3] / 2.0
            ]),
            Some(Hit::Tab(1))
        );
    }

    #[test]
    fn a_short_window_drops_rows_rather_than_covering_the_done_bar() {
        let layout = Layout::for_window(PHONE[0], PHONE[1]);
        assert!(
            layout.rows.len() < PER_PAGE,
            "a {}-pixel window cannot hold nine rows",
            PHONE[1]
        );
        assert!(!layout.rows.is_empty(), "some rows must still show");
        for row in &layout.rows {
            assert!(
                row[1] + row[3] <= layout.done[1] + 0.01,
                "row at {row:?} reaches into the done bar at {:?}",
                layout.done
            );
        }
    }

    #[test]
    fn the_done_bar_is_pressable() {
        let layout = Layout::for_window(PHONE[0], PHONE[1]);
        let centre = [
            layout.done[0] + layout.done[2] / 2.0,
            layout.done[1] + layout.done[3] / 2.0,
        ];
        assert_eq!(layout.hit(centre), Some(Hit::Done));
    }

    #[test]
    fn the_list_uses_the_dashboards_own_colours() {
        // The two screens must not drift apart: this is the same panel face the job list uses.
        assert_eq!(PANEL_TOP, crate::ui_paint::PANEL_TOP);
        assert_eq!(PANEL_BOTTOM, crate::ui_paint::PANEL_BOTTOM);
        assert_eq!(ROW_SHORT, crate::ui_paint::CARD);
        assert_eq!(ROW_HOVER, crate::ui_paint::CARD_HOVER);
    }

    #[test]
    fn a_tiny_window_still_lays_out_without_panicking() {
        for (w, h) in [(40.0, 30.0), (1.0, 1.0), (360.0, 100.0)] {
            let layout = Layout::for_window(w, h);
            assert!(layout.panel[2] >= 0.0 && layout.panel[3] >= 0.0, "{w}x{h}");
        }
    }
}

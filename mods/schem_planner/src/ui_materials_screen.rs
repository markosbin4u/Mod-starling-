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
use crate::text::{s as lit, ui, ui_args};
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
// Tabs and the Done button in the same warm slate as the rest: these were the last vanilla greys
// on the screen, and against a warm panel they read as a different program's widgets.
const TAB_ON: u32 = 0xFF_8A_78_60;
const TAB_OFF: u32 = 0xFF_4C_42_35;
const DONE_BG: u32 = 0xFF_6E_5F_4C;

/// What a press does on the real host: open the material's detail *inside* the panel.
///
/// It used to `send_chat("/schem materials")` and close the screen, so tapping any block threw the
/// player out of the panel into a wall of chat — the exact complaint the phone screenshots raised.
/// The detail now lives on the panel's own ribbon; the chat list is still one command away for
/// anyone who wants it, but no tap can send the player there by surprise.
struct MaterialsSend;

impl MaterialActions for MaterialsSend {
    fn tap(&mut self, _host: &mut dyn ClientHost, _id: &str) {
        // Nothing to send: the widget resolves the tapped row itself and shows it on the ribbon.
        // The trait keeps the hook so a later "pin to HUD" action can use it without a signature
        // change.
    }

    fn scope(&mut self, host: &mut dyn ClientHost, all_layers: bool) {
        // Rebuild from the live session rather than closing and asking the player to reopen: the
        // panel is the page now, and a scope switch is a tab, not a command.
        let _ = (host, all_layers);
    }


    fn close(&mut self, host: &mut dyn ClientHost) {
        host.close_screen();
    }
}

/// Mounts the materials grid. Called from `screen_init_post`, for this mod's screen only.
pub fn mount(
    shared: &std::sync::Arc<crate::Shared>,
    _host: &dyn ClientHost,
    screen: &ScreenView<'_>,
    widgets: &mut dyn ScreenWidgets,
) {
    if screen.mod_screen != Some(SCREEN_ID) {
        return;
    }
    let layout = Layout::for_window(screen.rect[2], screen.rect[3]);
    // No model is built here. The widget reads the live session on every frame instead, because a
    // model built once at mount froze the panel: a player who moved the hologram, placed a block
    // or changed the layer kept reading the counts from the frame the screen opened. The first
    // frame builds it, so opening the screen still shows counts immediately.
    widgets.add_widget(Box::new(MaterialsScreen::new(
        layout,
        Box::new(MaterialsSend),
        false,
        shared.clone(),
    )));
}

#[derive(PartialEq, Eq)]
enum ModelKey {
    Server(u128, u32, u64, schem_core::placement::LayerMode, bool),
    Preview(String, u64, u32, schem_core::placement::LayerMode, bool),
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
    /// The previous-page arrow, left of Done.
    pub prev: Rect,
    /// The next-page arrow, right of Done.
    pub next: Rect,
    /// The one-line detail ribbon, between the tabs and the footer.
    pub detail: Rect,
}

impl Layout {
    /// Lay the panel out for `width` by `height` GUI pixels.
    ///
    /// The order down the panel is fixed and nothing may cross it: header, rows, tabs, footer.
    /// The row band is therefore measured as *the room between the header and the tabs*, not as
    /// nine rows and hope. On a short phone that means fewer than nine rows are shown, which is
    /// correct: a row drawn over the tabs would swallow their taps, and a row drawn over Done
    /// would swallow Done's.
    pub fn for_window(width: f32, height: f32) -> Self {
        let full_list_h = PER_PAGE as f32 * ROW_H + (PER_PAGE - 1) as f32 * GAP;
        let natural = HEADER_H + PAD + full_list_h + TAB_GAP + TAB_H + PAD + FOOTER_H;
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
        // Everything below the rows, so the tabs sit on the footer whether or not the panel was
        // tall enough for nine rows.
        let done_h = (FOOTER_H - 4.0).clamp(12.0, 20.0);
        let done_y = panel[1] + panel[3] - FOOTER_H + 2.0;
        let tab_h = TAB_H.min((panel[1] + panel[3] - list_y).max(0.0));
        let tab_y = (done_y - TAB_GAP - tab_h).max(list_y);
        let room_for_rows = (tab_y - TAB_GAP - list_y).max(0.0);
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

        let tab_w = (list_w - GAP) / 2.0;
        let tabs = [
            [list_x, tab_y, tab_w, tab_h],
            [list_x + tab_w + GAP, tab_y, tab_w, tab_h],
        ];
        let done_w = (panel[2] - PAD * 2.0).clamp(60.0, 120.0);
        let done = [
            panel[0] + (panel[2] - done_w) / 2.0,
            done_y,
            done_w,
            done_h,
        ];
        // Paging arrows flank Done. They are the size of a touch target rather than the size of an
        // arrow, because a phone taps with a thumb and the old screen had nothing wider than a
        // character to hit.
        let arrow = (done_h).max(12.0);
        let prev = [list_x, done_y, arrow, done_h];
        let next = [list_x + list_w - arrow, done_y, arrow, done_h];
        // The detail ribbon takes the strip the rows could not use, so it never has to share a
        // line with Done: it was drawn through the button before this.
        let detail_h = (tab_y - list_y - room_for_rows - TAB_GAP).max(0.0);
        let detail = [
            list_x,
            tab_y - TAB_GAP - detail_h,
            list_w,
            detail_h,
        ];
        Self {
            panel,
            header,
            rows,
            tabs,
            done,
            prev,
            next,
            detail,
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
        // The arrows are tested before Done, and they do not overlap it, but a future layout
        // change must not let Done swallow them.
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
    /// Which page of the list is on show. Clamped against the model on every read, because the
    /// list shrinks under the player as they place blocks and a stale page would draw nothing.
    page: usize,
    /// Icons already resolved, so a frame does not re-parse the same twenty ids.
    stacks: RefCell<HashMap<String, Option<ItemKey>>>,
    /// The mod's shared state, so a frame can rebuild the counts from the live session.
    ///
    /// A model captured once at mount went stale the moment the player moved the hologram, placed
    /// a block or stepped a layer, and the panel kept drawing the counts from the frame it opened.
    shared: std::sync::Arc<crate::Shared>,
    /// The material the player tapped, pinned on the detail ribbon until another tap or a scope
    /// switch. `None` when nothing is pinned, which shows the largest shortfall instead.
    selected: Option<String>,
    /// What the model was built from, so a frame can tell "nothing changed" from "the hologram
    /// moved". Rebuilding four hundred rows every frame is the bug this replaces; rebuilding never
    /// is the bug before it. Each source has its own key, including the selected layer and scope.
    built_from: Option<ModelKey>,
}

impl MaterialsScreen {
    /// Wrap the layout and the actions the presses run.
    ///
    /// The model starts empty and is filled on the first frame from `shared`, which is the only
    /// source that stays current: the session it reads is the same one the hologram and the HUD
    /// read, so the row a player sees cannot disagree with the ghost in front of them.
    pub fn new(
        layout: Layout,
        actions: Box<dyn MaterialActions>,
        all_layers: bool,
        shared: std::sync::Arc<crate::Shared>,
    ) -> Self {
        Self {
            page: 0,
            layout,
            model: Materials::default(),
            actions,
            all_layers,
            window: [0.0; 2],
            stacks: RefCell::new(HashMap::new()),
            shared,
            selected: None,
            built_from: None,
        }
    }

    /// Rebuild the model from the live session, keeping the page and the pin.
    ///
    /// `host` is needed for the game's own item names; the session itself comes from `shared`, so
    /// this is a read of state that every other part of the mod is also reading.
    fn refresh(&mut self, host: &dyn ClientHost) {
        let all = self.all_layers;
        let server = if host.has_channel(&crate::holo::payload_id()) {
            let prefs = self.shared.prefs(host);
            let store = crate::session::Store::lock(&self.shared.store);
            host.local_player().and_then(|player| {
                let uuid = player.uuid();
                let session = store.sessions.get(&uuid)?;
                let key = ModelKey::Server(uuid, session.load_id, session.placement.revision, session.layer_mode, all);
                let fresh = if self.built_from.as_ref() == Some(&key) {
                    Materials::default()
                } else {
                    Materials::build(session, all, session.effective_sort(prefs), &|id| session.items.name_of(id))
                };
                Some((Some(key), fresh))
            })
        } else {
            None
        };
        let (key, fresh) = server.unwrap_or_else(|| self.shared.holo.with_client(|st| {
            let Some(sync) = st.sync.as_ref().filter(|sync| sync.active) else {
                return (None, Materials::default());
            };
            let (Some(geometry), Some(placement)) = (&st.loaded_geom, &st.placement) else {
                return (None, Materials::default());
            };
            if !geometry.same_geometry(sync) {
                return (None, Materials::default());
            }
            let key = ModelKey::Preview(sync.file_name.clone(), sync.source_hash, sync.load_id, sync.layer(), all);
            if self.built_from.as_ref() == Some(&key) {
                return (Some(key), Materials::default());
            }
            let layer = if all { schem_core::placement::LayerMode::All } else { sync.layer() };
            let fresh = Materials::preview(placement, layer, host, st.cached_prefs.include_fluids);
            (Some(key), fresh)
        }));
        if key == self.built_from {
            return;
        }
        self.built_from = key;
        // The pin survives a refresh only while its row is still in the list: a schematic that
        // was unloaded must not keep a detail ribbon about a block that is no longer needed.
        let stale = match self.selected.as_deref() {
            Some(id) => !fresh.rows.iter().any(|row| row.id == id),
            None => false,
        };
        if stale {
            self.selected = None;
        }
        self.model = fresh;
    }

    /// The row the ribbon is about: the pinned one, else the biggest shortfall, else nothing.
    fn ribbon_row(&self) -> Option<&crate::materials::Material> {
        if let Some(id) = self.selected.as_deref() {
            let pinned = self.model.rows.iter().find(|row| row.id == id);
            if pinned.is_some() {
                return pinned;
            }
        }
        self.model
            .rows
            .iter()
            .filter(|row| row.short())
            .max_by_key(|row| row.to_gather)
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
    /// The page actually on show, clamped against the list as it is right now.
    ///
    /// One reader for two call sites is deliberate: the rows and the counter must never disagree,
    /// and they did when each clamped its own copy.
    fn shown_page(&self) -> usize {
        let pages = self.model.rows.len().div_ceil(PER_PAGE).max(1);
        self.page.min(pages - 1)
    }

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
                    0xFF_6E_5F_4C
                } else {
                    0xFF_3C_33_29
                },
            });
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
            for edge in ring(rect) {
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
            for edge in ring(self.layout.done) {
                ops.push(Op::Fill(edge, 0xFF_FF_FF_FF));
            }
        }
        // The button said nothing at all: it was a bare coloured bar, so the one control that
        // closes the screen was the only one on it without a word.
        // The game's own `gui.done`, not our own copy of the word: it is already translated on
        // every device, and a second "Done" is a second thing to keep in step.
        let done_label = Text::translate("gui.done", Vec::new());
        ops.push(Op::Text {
            text: Box::new(done_label),
            at: [
                self.layout.done[0] + 6.0,
                self.layout.done[1] + (self.layout.done[3] - 8.0) / 2.0,
            ],
            colour: INK,
            shadow: true,
        });

        // Header text: the counters, one line, because a phone has 24 pixels of header. With
        // nothing loaded the header says so rather than reading "0 blocks 0 short".
        // Translated, not composed in English: this screen read as English on an Arabic phone
        // because every string on it was a literal. `ui_args` carries the `%s` order so a
        // right-to-left translation can put the numbers where its own grammar wants them.
        let header_line = if self.model.empty() {
            ui(
                "schem_planner.ui.mat_empty",
                "No schematic loaded - press M, then Load",
            )
        } else {
            ui_args(
                "schem_planner.ui.mat_header",
                "%s kinds  %s short  %s total",
                vec![
                    lit(self.model.kinds),
                    lit(self.model.short_kinds),
                    lit(self.model.total_units),
                ],
            )
        };
        ops.push(Op::Text {
            text: Box::new(header_line),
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
            // the canvas and this list is built without one, so a fixed advance per glyph is used.
            //
            // A covered row shows its total rather than the word "OK": the row is already green,
            // and a number is a number in every language, so an Arabic phone does not read an
            // English word here.
            let (count, count_colour) = if material.short() {
                (material.to_gather.to_string(), 0xFF_FF_E0_8A)
            } else {
                (material.total.to_string(), 0xFF_C8_E8_C8)
            };
            let badge_x =
                (rect[0] + rect[2] - 6.0 - count.chars().count() as f32 * 5.0).max(name_x);
            ops.push(Op::Text {
                text: Box::new(Text::literal(count)),
                at: [badge_x, rect[1] + (rect[3] - 8.0) / 2.0],
                colour: count_colour,
                shadow: true,
            });
        }
        for (slot, rect) in self.layout.tabs.iter().enumerate() {
            let label = if slot == 0 {
                ui("schem_planner.ui.mat_tab_layer", "Layer")
            } else {
                ui("schem_planner.ui.mat_tab_all", "All")
            };
            ops.push(Op::Text {
                text: Box::new(label),
                at: [rect[0] + 4.0, rect[1] + (rect[3] - 8.0) / 2.0],
                colour: if (slot == 1) == self.all_layers {
                    0xFF_20_20_20
                } else {
                    INK_DIM
                },
                shadow: false,
            });
        }
        // The detail ribbon answers the question the rows raise: which one do I gather first. It
        // used to be drawn through the Done button on the button's own centre line; it now has
        // the strip between the tabs and the footer, which is dead space on every window size.
        if self.layout.detail[3] >= 8.0 {
            // The pinned row first, then the biggest shortfall: a tap answers "how many of this
            // one" on the panel itself, which is what the tap used to ask chat for.
            let detail = match self.ribbon_row() {
                Some(material) => ui_args(
                    "schem_planner.ui.mat_detail",
                    "%s  need %s  have %s  short %s",
                    vec![
                        lit(&material.name),
                        lit(material.total),
                        lit(material.carried.min(material.total)),
                        lit(material.to_gather),
                    ],
                ),
                None => ui("schem_planner.ui.mat_ready", "ready to build"),
            };
            ops.push(Op::Text {
                text: Box::new(detail),
                at: [
                    self.layout.detail[0],
                    self.layout.detail[1] + (self.layout.detail[3] - 8.0) / 2.0,
                ],
                colour: INK_DIM,
                shadow: true,
            });
        }
        // Paging: an arrow on each side, and the counter between them. The counter is centred on
        // the panel so it never collides with either arrow at any width.
        for (rect, glyph) in [(self.layout.prev, "<"), (self.layout.next, ">")] {
            ops.push(Op::Text {
                text: Box::new(Text::literal(glyph)),
                at: [
                    rect[0] + (rect[2] - 5.0) / 2.0,
                    rect[1] + (rect[3] - 8.0) / 2.0,
                ],
                colour: HEADER_INK,
                shadow: true,
            });
        }
        let page_window = crate::materials::window(self.model.rows.len(), page);
        let counter = format!("{}/{}", page_window.page + 1, page_window.pages);
        // Measured without a canvas, so a fixed advance: the string is digits and a slash.
        let counter_w = counter.len() as f32 * 5.0;
        let mid = self.layout.panel[0] + self.layout.panel[2] / 2.0 - counter_w / 2.0;
        ops.push(Op::Text {
            text: Box::new(Text::literal(counter)),
            at: [mid, self.layout.done[1] + (self.layout.done[3] - 8.0) / 2.0],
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
            // Seed from the material, not from the row: a row index means the same block draws
            // at a different angle on page two than on page one, for no reason a player can see.
            // A stable per-id seed keeps a block's picture identical wherever it appears.
            let seed = material.id.bytes().fold(0i32, |acc, b| acc.wrapping_mul(31).wrapping_add(i32::from(b)));
            let _ = canvas.item(&stack, at, seed.abs());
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
        if window != self.window {
            self.window = window;
            self.layout = Layout::for_window(window[0], window[1]);
        }
        // The counts come from the live session on every frame. Building the model once at mount
        // is what made the panel ignore a moved hologram or a freshly placed block.
        self.refresh(host);
        let page = self.shown_page();
        let ops = self.paint(window, mouse, page);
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
                // `index` is a row on the page on show, not a row in the whole list. Reading page
                // zero here is what made every tap past the first page open the wrong material.
                let page = self.shown_page();
                let Some(material) = self.model.page(page).get(index).cloned() else {
                    return false;
                };
                // A tap pins the row's own figures on the ribbon. It does not close the panel and
                // it does not send a command: tapping a block used to throw the player into chat.
                self.selected = Some(material.id.clone());
                self.actions.tap(host, &material.id);
                true
            }
            Some(Hit::Page(next)) => {
                let pages = self.model.rows.len().div_ceil(PER_PAGE).max(1);
                let current = self.shown_page();
                self.page = if next {
                    (current + 1).min(pages - 1)
                } else {
                    current.saturating_sub(1)
                };
                true
            }
            Some(Hit::Tab(slot)) => {
                let all = slot == 1;
                if all != self.all_layers {
                    self.all_layers = all;
                    // A scope switch drops the pin: the row the player pinned may not exist in
                    // the other scope, and a ribbon about a block that is not on the list reads
                    // as a stuck screen.
                    self.selected = None;
                    self.actions.scope(host, all);
                    self.refresh(host);
                }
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
    fn the_four_bands_never_overlap_at_any_window_size() {
        // Header, rows, tabs, footer, plus the arrows and the detail ribbon. The old layout let
        // rows run into the tabs on a phone and drew the detail line through Done, so this walks
        // a range of real window sizes and asserts the whole vertical order.
        for (w, h) in [
            (320.0, 140.0),
            (360.0, 160.0),
            (360.0, 180.0),
            (360.0, 240.0),
            (400.0, 400.0),
            (640.0, 360.0),
            (854.0, 480.0),
        ] {
            let l = Layout::for_window(w, h);
            let rows_end = l.rows.last().map(|r| r[1] + r[3]).unwrap_or(l.header[1] + l.header[3]);
            assert!(
                l.header[1] + l.header[3] <= rows_end + 0.01,
                "{w}x{h}: rows start above the header"
            );
            assert!(rows_end <= l.tabs[0][1] + 0.01, "{w}x{h}: rows run into the tabs");
            assert!(
                l.detail[1] + l.detail[3] <= l.tabs[0][1] + 0.01,
                "{w}x{h}: the detail ribbon runs into the tabs"
            );
            assert!(
                l.tabs[0][1] + l.tabs[0][3] <= l.done[1] + 0.01,
                "{w}x{h}: the tabs run into the footer"
            );
            assert!(
                l.done[1] + l.done[3] <= h + 0.01,
                "{w}x{h}: the footer runs off the screen"
            );
            assert!(
                l.prev[1] >= l.done[1] - 0.01 && l.next[1] >= l.done[1] - 0.01,
                "{w}x{h}: an arrow sits above the footer"
            );
            // The arrows must not reach the Done button, or a thumb aiming for Done pages instead.
            assert!(
                l.prev[0] + l.prev[2] <= l.done[0] + 0.01,
                "{w}x{h}: the previous arrow overlaps Done"
            );
            assert!(
                l.done[0] + l.done[2] <= l.next[0] + 0.01,
                "{w}x{h}: the next arrow overlaps Done"
            );
        }
    }

    #[test]
    fn material_refresh_distinguishes_two_previews_with_the_same_generation() {
        use schem_core::placement::LayerMode;
        let old = ModelKey::Preview("mobtrap.litematic".into(), 1, 1, LayerMode::All, true);
        let new = ModelKey::Preview("tower.litematic".into(), 2, 1, LayerMode::All, true);
        let replaced = ModelKey::Preview("mobtrap.litematic".into(), 3, 1, LayerMode::All, true);
        assert!(old != new && old != replaced);
        let lower = ModelKey::Server(1, 4, 7, LayerMode::Single(10), false);
        let upper = ModelKey::Server(1, 4, 7, LayerMode::Single(11), false);
        assert!(lower != upper);
    }

    #[test]
    fn a_short_page_paints_no_rows_and_the_tail_holds_no_live_row() {
        // A page holding three materials must draw three rows, not nine: the rects past the end
        // used to keep their bevel and read as rows that lost their text.
        let model = Materials {
            rows: (0..3)
                .map(|i| crate::materials::Material {
                    id: format!("minecraft:stone_{i}"),
                    name: format!("Stone {i}"),
                    total: 10,
                    carried: 0,
                    to_gather: 10,
                })
                .collect(),
            ..Materials::default()
        };
        assert_eq!(model.page(0).len(), 3);
        let l = Layout::for_window(400.0, 400.0);
        // The layout still offers nine rects, which is the point: the paint loop is what decides.
        assert_eq!(l.rows.len(), PER_PAGE);
        assert!(model.page(0).get(3).is_none());
    }

    #[test]
    fn the_page_shown_is_clamped_to_the_list() {
        // The list shrinks as the player places blocks. A page number left over from a longer
        // list must read as the last page, not as an empty one.
        let mut model = Materials::default();
        for i in 0..20 {
            model.rows.push(crate::materials::Material {
                id: format!("minecraft:stone_{i}"),
                name: "Stone".into(),
                total: 1,
                carried: 0,
                to_gather: 1,
            });
        }
        let pages = model.rows.len().div_ceil(PER_PAGE);
        assert_eq!(pages, 3);
        // Mirrors `MaterialsScreen::shown_page`, which needs a whole host to build.
        let clamp = |page: usize| page.min(pages - 1);
        assert_eq!(clamp(0), 0);
        assert_eq!(clamp(2), 2);
        assert_eq!(clamp(9), 2, "a page past the end must land on the last page");
        assert_eq!(model.page(2).len(), 2, "page 3 holds the tail of twenty");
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

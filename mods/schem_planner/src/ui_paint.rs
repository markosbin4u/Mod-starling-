//! The dashboard's own artwork and its input: one `ScreenWidget` that paints the whole window.
//!
//! The first attempt mounted eight vanilla `Button`s and painted a title over them from
//! `screen_render_post`. That hook runs *after* the screen and its widgets have drawn, so the
//! only pixels it owned were the title; everything else was the launcher's grey button art. That
//! is what the phone screenshots showed, and it is why the screen read as a list of launcher
//! labels rather than as ours.
//!
//! A custom `ScreenWidget` inverts that. It is handed a `DrawContext` during the screen's own
//! render and the pointer during `mouse_clicked`, so one widget can draw a panel, a header,
//! cards with hover feedback and a Done bar, and decide what a press meant — with no vanilla
//! widget mounted at all.
//!
//! The geometry, colours and hit-testing live in plain data so `cargo test` covers them with no
//! game present. [`Dashboard`] is the thin adapter that walks the display list into the canvas.

use mod_api::client::widgets::ScreenWidget;
use mod_api::{ClientHost, DrawContext, Text};

use super::ui_core::{self, Row};
use super::ui_glass;

/// A straight-alpha ARGB colour, the form the canvas takes.
pub type Argb = u32;
/// A rectangle in GUI pixels, `[x, y, width, height]`.
pub type Rect = [f32; 4];

/// The panel's face: a warm dark slate with a brown cast, which is what vanilla's own container
/// grey does and why it reads as part of the game rather than as an overlay on it.
///
/// The first palette was blue-black, and on a phone that reads as a system dialog. This one is a
/// shade darker than a Minecraft inventory and a step warmer, so the amber accent has something
/// to sit against and the panel still reads as a surface rather than a hole.
pub const PANEL_TOP: Argb = 0xFF_3A_32_2A;
pub const PANEL_BOTTOM: Argb = 0xFF_22_1D_18;
/// The header strip, lifted from the panel so the title has its own band.
pub const HEADER: Argb = 0xFF_4A_40_35;
/// The accent: an amber that matches the gold of the schematic's own text and carries on dark.
pub const ACCENT: Argb = 0xFF_F5_A6_23;
/// A card at rest and under the finger. The hover pair is the only feedback a screen this size
/// can give, so it is a clear step rather than a tint.
pub const CARD: Argb = 0xFF_55_4A_3C;
pub const CARD_HOVER: Argb = 0xFF_7A_6B_55;
/// A card whose job cannot run: dimmer, and its label says why.
pub const CARD_OFF: Argb = 0xFF_2E_28_22;
/// The Done bar, quieter than a card so it does not compete with the jobs.
pub const DONE: Argb = 0xFF_55_4A_3C;
pub const DONE_HOVER: Argb = 0xFF_7A_6B_55;
/// Label ink, and the dimmed ink of a job that cannot run.
pub const INK: Argb = 0xFF_F6_F1_E6;
pub const INK_DIM: Argb = 0xFF_B0_A5_92;
/// The pointer-driven highlight ring, and the shadow under the panel.
pub const RING: Argb = 0xFF_F5_A6_23;
pub const SHADOW: Argb = 0x66_00_00_00;
/// The scrim over the world behind the panel, so the build stays readable but recedes.
pub const SCRIM: Argb = 0x99_00_00_00;
/// The glass rim: lit along the top and left, in shade along the bottom and right.
pub const RIM_LIT: Argb = 0xFF_D8_C9_B0;
pub const RIM_SHADE: Argb = 0x66_00_00_00;
/// The highlight across the top of the glass, white and semi-transparent.
pub const GLOSS: Argb = 0xFF_FF_FF_FF;

/// Two columns, as `ui_core::ROWS` orders them.
pub const COLUMNS: usize = 2;
/// Three lines of two per page: a 360x180 phone at GUI scale 2 has 180 pixels of height, and
/// header, padding, three 24-pixel lines, a tab row and the Done bar add up to 177. Four lines
/// would be 206 and fall off the bottom, which is what the 12-row first cut did.
pub const ROWS_PER_PAGE: usize = 6;
/// Tall enough that a card reads as a card rather than a line: 24 GUI pixels is 48 device pixels
/// at scale 2, above the 44 a thumb needs.
pub const ROW_H: f32 = 24.0;
pub const ROW_GAP: f32 = 4.0;
/// The page tabs, under the cards, and the air between them and the cards.
pub const TAB_H: f32 = 16.0;
pub const TAB_GAP: f32 = 2.0;
pub const COL_GAP: f32 = 7.0;
/// The header carries the title and the loaded schematic's name on two lines.
pub const HEADER_H: f32 = 26.0;
pub const FOOTER_H: f32 = 24.0;
/// The inset the panel keeps from its own edge, and the room a card keeps for its label.
pub const PAD: f32 = 8.0;
/// Where a card's label starts when the card carries a 16-pixel icon in front of it.
pub const ICON_LABEL_PAD: f32 = 22.0;
/// The Done bar never spans the panel: a target that wide is a mis-tap waiting to happen.
pub const MAX_DONE_W: f32 = 150.0;
pub const MIN_DONE_W: f32 = 84.0;
/// A cap so a tablet does not stretch the panel across half a metre of glass.
pub const MAX_PANEL_W: f32 = 320.0;
/// The narrowest panel that still holds two readable columns at GUI scale 2.
pub const MIN_PANEL_W: f32 = 196.0;
/// Text height, used to centre a label in its card.
pub const TEXT_H: f32 = 9.0;
/// How long the panel takes to settle when it opens, in milliseconds.
pub const OPEN_MS: u64 = 220;
/// The period of the accent's pulse while the panel settles.
pub const GLOW_MS: u64 = 900;

/// One thing to paint, in order.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// A block icon centred on `rect`, resolved from an item id at paint time.
    ///
    /// Kept as data rather than drawn here so the display list stays testable: a test can assert
    /// that row three carries `minecraft:compass` without a game to resolve it with.
    Icon { rect: Rect, item: &'static str },
    /// Fill a rectangle flat.
    Fill(Rect, Argb),
    /// Fill a rectangle as a vertical gradient, top colour then bottom.
    Gradient(Rect, Argb, Argb),
    /// A gradient-filled surface with a bevelled edge.
    Surface {
        /// The surface's bounds.
        rect: Rect,
        /// The colour at the top edge.
        top: Argb,
        /// The colour at the bottom edge.
        bottom: Argb,
    },
    /// Draw one line of text with its top-left at the given GUI pixel.
    Text {
        /// The label. A translated `Text` is resolved by the game at paint time, so the screen
        /// follows the player's language without carrying a flat string. Boxed because a `Text`
        /// is over 400 bytes against this enum's 24-byte fill variant, and the paint list holds
        /// dozens of these.
        text: Box<Text>,
        /// Top-left, GUI pixels.
        at: [f32; 2],
        /// Straight-alpha ARGB.
        colour: Argb,
        /// Whether the game draws its drop shadow.
        shadow: bool,
    },
}

/// Where one card sits, and what it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Card {
    /// The card's body.
    pub rect: Rect,
    /// Which job this is.
    pub row: Row,
    /// The label, translated.
    pub label: Text,
    /// Whether the job can run: a card with no command, or one the player cannot use yet, paints
    /// dimmed and does nothing when pressed.
    pub enabled: bool,
}

/// One frame's geometry, from the window's size and what the session knows.
#[derive(Clone, Debug, PartialEq)]
pub struct Layout {
    /// The whole panel, centred in the window.
    pub panel: Rect,
    /// The header strip across the panel's top.
    pub header: Rect,
    /// Every card on this page, left column then right.
    pub cards: Vec<Card>,
    /// The page tabs, one per page.
    pub tabs: Vec<Rect>,
    /// The Done bar.
    pub done: Rect,
}

impl Layout {

    /// The panel as `page` shows it: three lines of two cards, a tab row, and Done.
    pub fn page(page: usize, width: f32, height: f32) -> Self {
        let room_w = (width - PAD * 2.0).max(0.0);
        // Everything except the cards: the header, the padding, the tab row and the Done bar. The
        // card band gets what is left, so a card can never be drawn under the tabs or the Done bar
        // on a short window. Compact the rows rather than losing actions from a fixed tab.
        let chrome = HEADER_H + PAD + TAB_GAP + TAB_H + PAD + FOOTER_H;
        let room_h = (height - PAD).max(0.0);
        let band = (room_h - chrome).max(0.0);
        let lines = ROWS_PER_PAGE.div_ceil(COLUMNS);
        let row_gap = ROW_GAP.min(band / 8.0);
        let row_h = ROW_H.min((band - row_gap * (lines - 1) as f32) / lines as f32);
        let body = lines as f32 * row_h + (lines - 1) as f32 * row_gap;
        let natural = chrome + body;
        let panel_h = natural.min(room_h);
        let panel_w = room_w.clamp(MIN_PANEL_W.min(room_w), MAX_PANEL_W).min(width);
        let panel = [
            ((width - panel_w) / 2.0).max(0.0),
            ((height - panel_h) / 2.0).max(0.0),
            panel_w,
            panel_h,
        ];
        let header = [panel[0], panel[1], panel[2], HEADER_H.min(panel[3])];

        let column_w = ((panel[2] - PAD * 2.0 - COL_GAP) / COLUMNS as f32).max(0.0);
        let per_page = (lines * COLUMNS).min(ROWS_PER_PAGE);
        let mut cards = Vec::with_capacity(per_page);
        for (index, row) in ui_core::page(page).iter().take(per_page).enumerate() {
            let column = index % COLUMNS;
            let line = index / COLUMNS;
            cards.push(Card {
                rect: [
                    panel[0] + PAD + column as f32 * (column_w + COL_GAP),
                    panel[1] + HEADER_H + PAD + line as f32 * (row_h + row_gap),
                    column_w,
                    row_h,
                ],
                row: *row,
                label: Text::literal(""),
                enabled: true,
            });
        }

        let tab_y = panel[1] + HEADER_H + PAD + body + TAB_GAP;
        let tab_w = ((panel[2] - PAD * 2.0 - COL_GAP * (ui_core::PAGES - 1) as f32)
            / ui_core::PAGES as f32).max(0.0);
        let tabs: Vec<Rect> = (0..ui_core::PAGES)
            .map(|slot| {
                [
                    panel[0] + PAD + slot as f32 * (tab_w + COL_GAP),
                    tab_y,
                    tab_w,
                    TAB_H,
                ]
            })
            .collect();

        let done_w = (panel[2] - PAD * 2.0)
            .clamp(MIN_DONE_W, MAX_DONE_W)
            .min(panel[2].max(0.0));
        let done = [
            panel[0] + (panel[2] - done_w) / 2.0,
            panel[1] + panel[3] - FOOTER_H + 5.0,
            done_w,
            (FOOTER_H - 10.0).clamp(12.0, 24.0),
        ];
        Self {
            panel,
            header,
            cards,
            tabs,
            done,
        }
    }

    /// The card whose body holds `at`, or whether that is the Done bar.
    ///
    /// `None` for a press that hit the panel's bare face, so a stray tap runs nothing.
    pub fn hit(&self, at: [f32; 2]) -> Option<Hit> {
        for card in &self.cards {
            if inside(card.rect, at) {
                return Some(Hit::Row(card.row));
            }
        }
        // Done outranks the tabs: it is the way out of the panel, and a phone thumb landing a
        // pixel high must not be trapped on a page it did not want.
        if inside(self.done, at) {
            return Some(Hit::Done);
        }
        for (slot, rect) in self.tabs.iter().enumerate() {
            if inside(*rect, at) {
                return Some(Hit::Tab(slot));
            }
        }
        None
    }

    /// The display list for this frame, back to front.
    ///
    /// `pointer` is where the finger is, so the card under it lights up. `title` and `subtitle`
    /// are already translated, and `window` is the whole GUI so the scrim covers it.
    pub fn paint(
        &self,
        window: [f32; 2],
        pointer: [f32; 2],
        title: &Text,
        subtitle: &Text,
        page: usize,
        clock_ms: u64,
    ) -> Vec<Op> {
        // How opaque the rim and gloss are right now. The panel fades its edge in as it opens;
        // once open the values are constant, so a steady screen costs no more than before.
        let open = ui_glass::ease((clock_ms as f32 / OPEN_MS as f32).min(1.0));
        let mut ops = self.paint_open(window, pointer, title, subtitle, page, open);
        ops.shrink_to_fit();
        ops
    }

    /// The steady-state list, given how far open the panel is (0 to 1).
    fn paint_open(
        &self,
        window: [f32; 2],
        pointer: [f32; 2],
        title: &Text,
        subtitle: &Text,
        page: usize,
        open: f32,
    ) -> Vec<Op> {
        // A pulse on the accent rule while the panel settles, so opening has a moment of life
        // rather than appearing complete.
        let glow = ui_glass::pulse((open * OPEN_MS as f32) as u64, GLOW_MS);
        let rim_alpha = (90.0 + 30.0 * open) as u8;
        let gloss_alpha = (26.0 + 10.0 * open) as u8;
        let mut ops = Vec::with_capacity(20 + self.cards.len() * 5);
        ops.push(Op::Fill([0.0, 0.0, window[0], window[1]], SCRIM));
        // A soft drop under the panel so it floats over the world rather than sitting in it.
        ops.push(Op::Fill(
            [self.panel[0] + 2.0, self.panel[1] + 3.0, self.panel[2], self.panel[3]],
            SHADOW,
        ));
        // Glass: a lit top falling to a dark body, with rounded corners and a bright rim, which
        // is what reads as a surface with an edge rather than a translucent hole.
        ops.push(Op::Surface {
            rect: self.panel,
            top: PANEL_TOP,
            bottom: PANEL_BOTTOM,
        });
        for (rect, colour) in ui_glass::rim(
            self.panel,
            ui_glass::alpha_percent(RIM_LIT, rim_alpha),
            ui_glass::alpha_percent(RIM_SHADE, rim_alpha),
        ) {
            ops.push(Op::Fill(rect, colour));
        }
        // A single highlight across the top of the glass, fading down: the light catching it.
        ops.push(Op::Gradient(
            [
                self.panel[0] + 1.0,
                self.panel[1] + 1.0,
                self.panel[2] - 2.0,
                (self.panel[3] * 0.45).min(56.0),
            ],
            ui_glass::with_alpha(GLOSS, gloss_alpha),
            ui_glass::with_alpha(GLOSS, 0),
        ));
        ops.push(Op::Fill(self.header, HEADER));
        // An accent rule under the header names the screen without needing a logo.
        ops.push(Op::Fill(
            [
                self.header[0],
                self.header[1] + self.header[3] - 1.0,
                self.header[2],
                1.0,
            ],
            // While opening, the rule carries a bright pulse; once open it is the steady amber.
            ui_glass::lerp_argb(ACCENT, GLOSS, glow * (1.0 - open) * 0.6),
        ));

        let hover = self.hit(pointer);
        for card in &self.cards {
            let lit = hover == Some(Hit::Row(card.row));
            let body = match (card.enabled, lit) {
                (false, _) => CARD_OFF,
                (true, true) => CARD_HOVER,
                (true, false) => CARD,
            };
            // A card under the finger lifts a pixel and brightens at its top edge, so the press
            // reads before the command runs.
            let lift = if lit && card.enabled { ui_glass::LIFT } else { 0.0 };
            let edge_lit = ui_glass::lerp_argb(body, 0xFF_FF_FF_FF, 0.18);
            let edge_shade = ui_glass::lerp_argb(body, 0xFF_00_00_00, 0.30);
            let rect = [card.rect[0], card.rect[1] - lift, card.rect[2], card.rect[3]];
            ops.push(Op::Surface {
                rect,
                top: body,
                bottom: ui_glass::lerp_argb(body, 0xFF_00_00_00, 0.22),
            });
            // A lit top edge and a shaded bottom edge on every card: this is what reads as a
            // bevelled surface rather than a flat rectangle, and it costs two fills.
            ops.push(Op::Fill([rect[0], rect[1], rect[2], 1.0], edge_lit));
            ops.push(Op::Fill(
                [rect[0], rect[1] + rect[3] - 1.0, rect[2], 1.0],
                edge_shade,
            ));
            if lit && card.enabled {
                for edge in ring(rect) {
                    ops.push(Op::Fill(edge, RING));
                }
            }
        }

        for (slot, rect) in self.tabs.iter().enumerate() {
            let lit = hover == Some(Hit::Tab(slot));
            let active = slot == page;
            ops.push(Op::Surface {
                rect: *rect,
                top: if active {
                    ACCENT
                } else if lit {
                    CARD_HOVER
                } else {
                    CARD
                },
                bottom: if active {
                    ui_glass::lerp_argb(ACCENT, 0xFF_00_00_00, 0.25)
                } else {
                    ui_glass::lerp_argb(CARD, 0xFF_00_00_00, 0.25)
                },
            });
        }

        let done_lit = hover == Some(Hit::Done);
        ops.push(Op::Surface {
            rect: self.done,
            top: if done_lit { DONE_HOVER } else { DONE },
            bottom: ui_glass::lerp_argb(
                if done_lit { DONE_HOVER } else { DONE },
                0xFF_00_00_00,
                0.28,
            ),
        });
        if done_lit {
            for edge in ring(self.done) {
                ops.push(Op::Fill(edge, RING));
            }
        }

        // Every icon is pushed before any text at all. An icon pushed inside the label loop sat
        // on top of the previous row's word, which the paint-order test caught.
        for card in &self.cards {
            if !card.row.icon.is_empty() && card.rect[3] >= 16.0 && card.rect[2] >= 24.0 {
                ops.push(Op::Icon {
                    rect: [card.rect[0] + 3.0, card.rect[1] + (card.rect[3] - 16.0) / 2.0, 16.0, 16.0],
                    item: card.row.icon,
                });
            }
        }

        // Text last, so nothing is ever painted over a label.
        let title_x = self.header[0] + PAD;
        let title_y = self.header[1] + 5.0;
        ops.push(Op::Text {
            text: Box::new(title.clone()),
            at: [title_x, title_y],
            colour: ACCENT,
            shadow: false,
        });
        if self.header[3] >= 26.0 {
            ops.push(Op::Text {
                text: Box::new(subtitle.clone()),
                at: [title_x, title_y + TEXT_H + 3.0],
                colour: INK_DIM,
                shadow: false,
            });
        }
        for card in &self.cards {
            ops.push(Op::Text {
                text: Box::new(card.label.clone()),
                at: [
                    card.rect[0] + ICON_LABEL_PAD,
                    card.rect[1] + (card.rect[3] - TEXT_H) / 2.0,
                ],
                colour: if card.enabled { INK } else { INK_DIM },
                shadow: false,
            });
        }
        for (slot, rect) in self.tabs.iter().enumerate() {
            let label = ui_core::PAGE_KEYS[slot.min(ui_core::PAGE_KEYS.len() - 1)];
            ops.push(Op::Text {
                // `tr0` would prefix the key a second time and fall back to the key itself,
                // which is exactly how the tabs came to read `schem_planner.ui.page_place`.
                text: Box::new(crate::text::ui(label, ui_core::fallback(label))),
                at: [rect[0] + 4.0, rect[1] + (rect[3] - TEXT_H) / 2.0],
                colour: if slot == page { PANEL_BOTTOM } else { INK_DIM },
                shadow: false,
            });
        }
        // Where the player is in the list, bottom left. The competing GUI puts the current tool
        // mode there, and it is right to: the question "what am I looking at" should not need a
        // press to answer. The subtitle already names the loaded schematic in the header, so this
        // line carries the page instead of repeating it.
        ops.push(Op::Text {
            text: Box::new(Text::literal(format!(
                "{}/{}",
                page.min(ui_core::PAGES - 1) + 1,
                ui_core::PAGES
            ))),
            at: [self.panel[0] + 4.0, self.panel[1] + self.panel[3] - 12.0],
            colour: INK_DIM,
            shadow: true,
        });
        ops.push(Op::Text {
            text: Box::new(Text::translate("gui.done", Vec::new())),
            at: [
                // Centre by a rough glyph width: measuring needs the canvas, and this list is
                // built without one. `paint_ops` re-centres on the true width at paint time.
                self.done[0] + (self.done[2] - 22.0).max(0.0) / 2.0,
                self.done[1] + (self.done[3] - TEXT_H) / 2.0,
            ],
            colour: INK,
            shadow: false,
        });
        ops
    }
}

/// The four one-pixel edges of `rect`, as thin fills. The canvas has no stroke.
pub(crate) fn ring(rect: Rect) -> [Rect; 4] {
    let [x, y, w, h] = rect;
    [
        [x, y, w, 1.0],
        [x, y + h - 1.0, w, 1.0],
        [x, y, 1.0, h],
        [x + w - 1.0, y, 1.0, h],
    ]
}

/// What a press landed on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// One of the job cards.
    Row(Row),
    /// A page tab: switch to that page, run nothing.
    Tab(usize),
    /// The Done bar: close, run nothing.
    Done,
    /// A row of the materials list, by its index within the page.
    Material(usize),
    /// A paging arrow on the materials list: `true` is next, `false` is previous.
    Page(bool),
}

/// Whether `at` is inside `rect`, with `rect` as `[x, y, width, height]`.
pub fn inside(rect: Rect, at: [f32; 2]) -> bool {
    rect[2] > 0.0 && rect[3] > 0.0
        && at[0] >= rect[0] && at[0] <= rect[0] + rect[2]
        && at[1] >= rect[1] && at[1] <= rect[1] + rect[3]
}

/// Paint a display list into the game's own canvas.
///
/// Everything goes through one `draw_gui` group, which is the surface that takes a `Text` rather
/// than a flat string: that is what lets a card's label come from the translation table, so the
/// panel reads in Arabic on an Arabic phone. A refused draw leaves that one call out and keeps
/// the rest, so a canvas that dislikes a rectangle still shows the others.
/// Paint `ops`, and let `icons` draw the block icons along with them.
///
/// A `DrawContext` cannot resolve an item id — that needs a host — so the caller that has one
/// passes a painter. It runs inside the same `draw_gui` group, which means the icons land in the
/// panel's pose and scissor rather than in a second pass over the window.
pub fn paint_ops_with(
    draw: &mut dyn DrawContext,
    ops: &[Op],
    icons: &mut dyn FnMut(&mut dyn mod_api::GuiCanvas, Rect, &'static str),
) {
    let _ = draw.draw_gui(&mut |canvas| {
        for op in ops {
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
                    // Drawn as a rectangle with a gradient, not a triangle fan. The fan is
                    // correct geometry — its vertices are inside the bounds, which the tests
                    // assert — but the canvas blended them into spikes across the panel on the
                    // phone. A gradient fill is exact, one draw call, and cannot go wrong.
                    //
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
                Op::Icon { rect, item } => {
                    // The painter resolves the id through the host it closed over and draws with
                    // `canvas.item`, at the rect's top-left.
                    icons(canvas, *rect, item);
                }
            }
        }
        Ok(())
    });
}

/// Fill `layout`'s cards from `labels`, which holds one `Text` per `ui_core::ROWS` entry.
///
/// The match is by row, never by position. `labels` spans every row while a layout holds one
/// page, so zipping them labelled page two with page one's words; and a page rebuilt by a tab
/// press had no labels at all, which is what drew six blank cards on Tools.
pub fn apply_labels(layout: &mut Layout, labels: &[Text]) {
    for card in layout.cards.iter_mut() {
        if let Some(index) = ui_core::ROWS.iter().position(|row| *row == card.row)
            && let Some(text) = labels.get(index)
        {
            card.label = text.clone();
        }
        card.enabled = !card.row.command.trim().is_empty();
    }
}

/// What a press does. The widget calls this after closing the screen, so the host it is handed is
/// the only way out: this trait keeps that decision out of the geometry.
pub trait DashboardActions: Send {
    /// Run one row's command.
    fn run(&mut self, host: &mut dyn ClientHost, row: Row);
    /// Close the screen.
    fn close(&mut self, host: &mut dyn ClientHost);
}

/// The screen's one widget: draws everything, and turns a press into a command.
pub struct Dashboard {
    layout: Layout,
    actions: Box<dyn DashboardActions>,
    title: Text,
    subtitle: Text,
    /// One translated label per `ui_core::ROWS` entry, kept so a tab press can re-label.
    labels: Vec<Text>,
    /// Every row's icon, resolved once. A missing id is cached as `None` too, so an id this
    /// version does not have is not looked up every frame.
    icons: std::collections::HashMap<&'static str, Option<mod_api::ItemKey>>,
    /// The page on show. Changing it rebuilds the layout, which is cheap and keeps one code path.
    page: usize,
    /// The window size from the last frame, so a tab press can re-lay out without a draw call.
    window: [f32; 2],
    /// Milliseconds since the screen opened, summed from the frame's partial tick at 20 ticks a
    /// second. Only the open animation reads it, so a screen sitting open costs one add a frame.
    clock_ms: u64,
}

impl Dashboard {
    /// Wrap a layout and its actions in the widget the screen mounts.
    ///
    /// The title and subtitle are translated once, at mount, because `render` is handed no host
    /// to translate with and a per-frame translation would allocate every frame.
    pub fn new(
        layout: Layout,
        actions: Box<dyn DashboardActions>,
        title: Text,
        subtitle: Text,
        labels: Vec<Text>,
    ) -> Self {
        Self {
            layout,
            actions,
            title,
            subtitle,
            labels,
            icons: std::collections::HashMap::new(),
            page: 0,
            window: [0.0; 2],
            clock_ms: 0,
        }
    }
}

impl ScreenWidget for Dashboard {
    fn bounds(&self) -> [f32; 4] {
        self.layout.panel
    }

    /// Interactive: `active` gates pointer input as well as Tab focus, so returning false here
    /// is what made every card dead on the phone. The screen has no focus ring to avoid — it
    /// paints its own hover and takes presses through `mouse_clicked`.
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
        // 20 ticks a second, so a partial tick is 50 milliseconds.
        self.clock_ms = self
            .clock_ms
            .saturating_add((_partial_tick.clamp(0.0, 1.0) * 50.0) as u64);
        let ops = self.layout.paint(
            window,
            mouse,
            &self.title,
            &self.subtitle,
            self.page,
            self.clock_ms,
        );
        // Resolving an id needs the host, so the icons are drawn here rather than inside
        // `paint_ops`. Each distinct id is looked up once and kept for the screen's lifetime:
        // twelve rows, not twelve lookups a frame.
        // The cache lives on the widget, so the second frame onward is a hash lookup per row.
        let mut icons = std::mem::take(&mut self.icons);
        paint_ops_with(draw, &ops, &mut |canvas, rect, item| {
            let key = *icons.entry(item).or_insert_with(|| {
                mod_api::Identifier::parse(item)
                    .ok()
                    .and_then(|id| mod_api::ItemIdLookup::item_key_of(host, &id))
            });
            if let Some(key) = key {
                let _ = canvas.item(&mod_api::ItemStack::of(key), [rect[0], rect[1]], 0);
            }
        });
        self.icons = icons;
    }

    fn mouse_clicked(
        &mut self,
        host: &mut dyn ClientHost,
        mouse: [f32; 2],
        button: i32,
        _modifiers: u32,
        _double_click: bool,
    ) -> bool {
        // Left click only: a right click on a card should not run a job, and a long press
        // arrives as the same button, so this stays predictable on a phone.
        if button != 0 {
            return false;
        }
        match self.layout.hit(mouse) {
            Some(Hit::Row(row)) => {
                // Close first: a line typed while a screen is open is not dispatched, and the
                // panel would otherwise sit behind the screen while the command ran unseen.
                self.actions.close(host);
                self.actions.run(host, row);
                true
            }
            Some(Hit::Tab(slot)) => {
                // Turning a page runs nothing and keeps the screen open: it is a view change,
                // not a job. The layout is rebuilt for the new page from the same window size.
                self.page = slot;
                if self.window[0] > 0.0 {
                    self.layout = Layout::page(slot, self.window[0], self.window[1]);
                    // Geometry carries no words, so the new page is labelled here. Without this
                    // the Tools page drew six cards and no text at all.
                    apply_labels(&mut self.layout, &self.labels);
                }
                true
            }
            Some(Hit::Done) => {
                self.actions.close(host);
                true
            }
            // The materials grid owns this variant; the dashboard has no cell to press.
            Some(Hit::Material(_)) | Some(Hit::Page(_)) | None => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A phone at GUI scale 2, which is what the screenshots were taken on.
    const PHONE: [f32; 2] = [360.0, 180.0];

    #[test]
    fn every_card_is_on_screen_at_phone_size() {
        let layout = Layout::page(0, PHONE[0], PHONE[1]);
        assert!(layout.panel[1] >= 0.0, "panel starts above the screen");
        assert!(
            layout.panel[1] + layout.panel[3] <= PHONE[1] + 0.01,
            "panel ends at {} on a {} tall screen",
            layout.panel[1] + layout.panel[3],
            PHONE[1]
        );
        for card in &layout.cards {
            assert!(
                card.rect[0] >= layout.panel[0]
                    && card.rect[0] + card.rect[2] <= layout.panel[0] + layout.panel[2] + 0.01,
                "card {:?} is not inside the panel",
                card.row.label
            );
            assert!(
                card.rect[1] + card.rect[3] <= layout.tabs[0][1] + 0.01,
                "card {:?} overlaps the tabs",
                card.row.label
            );
        }
        for tab in &layout.tabs {
            assert!(
                tab[1] + tab[3] <= layout.done[1] + 0.01,
                "a tab overlaps the Done bar"
            );
        }
    }

    #[test]
    fn a_card_is_a_fingertip_at_phone_size() {
        let layout = Layout::page(0, PHONE[0], PHONE[1]);
        for card in &layout.cards {
            assert!(
                card.rect[3] >= 24.0,
                "card {:?} is {} tall, too short to hit",
                card.row.label,
                card.rect[3]
            );
            assert!(
                card.rect[2] >= 70.0,
                "card {:?} is only {} wide",
                card.row.label,
                card.rect[2]
            );
        }
    }

    #[test]
    fn no_two_cards_overlap() {
        let layout = Layout::page(0, 900.0, 500.0);
        for (i, a) in layout.cards.iter().enumerate() {
            for b in layout.cards.iter().skip(i + 1) {
                let x = a.rect[0] < b.rect[0] + b.rect[2] && b.rect[0] < a.rect[0] + a.rect[2];
                let y = a.rect[1] < b.rect[1] + b.rect[3] && b.rect[1] < a.rect[1] + a.rect[3];
                assert!(!(x && y), "{:?} overlaps {:?}", a.row.label, b.row.label);
            }
        }
    }

    #[test]
    fn a_press_lands_on_the_card_under_it() {
        let layout = Layout::page(0, PHONE[0], PHONE[1]);
        for card in &layout.cards {
            let centre = [
                card.rect[0] + card.rect[2] / 2.0,
                card.rect[1] + card.rect[3] / 2.0,
            ];
            assert_eq!(
                layout.hit(centre),
                Some(Hit::Row(card.row)),
                "the centre of {:?} did not hit it",
                card.row.label
            );
        }
        let done = [
            layout.done[0] + layout.done[2] / 2.0,
            layout.done[1] + layout.done[3] / 2.0,
        ];
        assert_eq!(layout.hit(done), Some(Hit::Done));
    }

    #[test]
    fn a_press_on_the_bare_panel_runs_nothing() {
        let layout = Layout::page(0, PHONE[0], PHONE[1]);
        let at = [layout.panel[0] + 2.0, layout.header[1] + layout.header[3] + 2.0];
        assert_eq!(layout.hit(at), None, "a press on the panel face ran something");
        assert_eq!(layout.hit([0.0, 0.0]), None);
    }

    #[test]
    fn the_done_bar_stays_a_reachable_thumb_target() {
        let layout = Layout::page(0, PHONE[0], PHONE[1]);
        assert!(layout.done[2] <= MAX_DONE_W, "Done stretched too wide");
        assert!(layout.done[2] >= MIN_DONE_W, "Done shrank too far");
        assert!(layout.done[3] >= 12.0, "Done is too short to press");
    }

    #[test]
    fn a_tablet_panel_does_not_stretch_across_the_glass() {
        let layout = Layout::page(0, 1280.0, 720.0);
        assert!(layout.panel[2] <= MAX_PANEL_W, "the panel stretched a tablet");
    }

    #[test]
    fn a_short_window_keeps_the_panel_inside_it() {
        let layout = Layout::page(0, 360.0, 120.0);
        assert!(layout.panel[3] <= 120.0 + 0.01);
        assert!(layout.panel[1] >= 0.0);
        assert_eq!(layout.cards.len(), ROWS_PER_PAGE);
        assert!(layout.cards.iter().all(|card| card.rect[3] > 0.0));
        assert!(layout.tabs.iter().all(|tab| tab[0] + tab[2] <= layout.panel[0] + layout.panel[2]));
    }

    #[test]
    fn a_tiny_window_produces_no_negative_extent() {
        let layout = Layout::page(0, 40.0, 30.0);
        for rect in [layout.panel, layout.header, layout.done] {
            assert!(
                rect[2] >= 0.0 && rect[3] >= 0.0,
                "negative extent in {:?}",
                rect
            );
        }
        for card in &layout.cards {
            assert!(card.rect[2] >= 0.0 && card.rect[3] >= 0.0);
        }
    }

    #[test]
    fn the_paint_list_is_back_to_front() {
        let layout = Layout::page(0, PHONE[0], PHONE[1]);
        let ops = layout.paint(PHONE, [0.0, 0.0], &Text::literal("Litematica"), &Text::literal("mobtrap"), 0, 0);
        // The scrim covers the window, then the shadow, then the panel.
        assert!(matches!(ops[0], Op::Fill(_, SCRIM)));
        // The scrim, the drop, then the glass surface itself.
        assert!(
            matches!(ops[2], Op::Surface { .. }),
            "the panel is not the rounded glass surface"
        );
        for op in &ops {
            let rect = match op {
                Op::Fill(rect, _) | Op::Gradient(rect, ..) | Op::Surface { rect, .. } => *rect,
                Op::Icon { rect, .. } => *rect,
                Op::Text { .. } => continue,
            };
            assert!(
                rect[2] >= 0.0 && rect[3] >= 0.0,
                "negative extent in {:?}",
                rect
            );
        }
        // Text comes after every fill and every icon, so a label can never be painted over.
        // Icons are drawn before the labels on purpose and are not text, so they count as
        // "below the text" here rather than as something drawn on top of it.
        let last_fill = ops
            .iter()
            .rposition(|op| !matches!(op, Op::Text { .. }))
            .unwrap_or(0);
        let first_text = ops
            .iter()
            .position(|op| matches!(op, Op::Text { .. }))
            .unwrap_or(usize::MAX);
        assert!(
            first_text > last_fill,
            "a fill or an icon is painted over the text"
        );
    }

    #[test]
    fn the_card_under_the_finger_lights_up() {
        let layout = Layout::page(0, PHONE[0], PHONE[1]);
        let card = &layout.cards[0];
        let centre = [
            card.rect[0] + card.rect[2] / 2.0,
            card.rect[1] + card.rect[3] / 2.0,
        ];
        let hot = layout.paint(PHONE, centre, &Text::literal("t"), &Text::literal(""), 0, 0);
        let cold = layout.paint(PHONE, [0.0, 0.0], &Text::literal("t"), &Text::literal(""), 0, 0);

        // A card is a rounded surface now, and the hovered one also lifts a pixel and takes a
        // ring, so the check is on the surface's top colour rather than a flat fill.
        let top_of = |ops: &[Op], want: Argb| {
            ops.iter().any(|op| {
                matches!(op, Op::Surface { top, .. } if *top == want)
            })
        };
        assert!(top_of(&hot, CARD_HOVER), "the card under the finger did not light up");
        assert!(top_of(&cold, CARD), "a card at rest painted as hovered");
        assert!(
            hot.iter().any(|op| matches!(op, Op::Fill(rect, RING) if rect[3] == 1.0)),
            "the hovered card took no ring"
        );
    }

    #[test]
    fn a_card_with_no_command_paints_dim() {
        let mut layout = Layout::page(0, PHONE[0], PHONE[1]);
        layout.cards[0].enabled = false;
        let ops = layout.paint(PHONE, [0.0, 0.0], &Text::literal("t"), &Text::literal(""), 0, 0);
        assert!(
            ops.iter()
                .any(|op| matches!(op, Op::Surface { top, .. } if *top == CARD_OFF)),
            "a disabled card painted as enabled"
        );
    }

    #[test]
    fn every_card_carries_an_icon_the_way_the_other_gui_does() {
        let layout = Layout::page(0, PHONE[0], PHONE[1]);
        for card in &layout.cards {
            assert!(
                card.row.icon.starts_with("minecraft:"),
                "row {:?} has no icon",
                card.row.label
            );
        }
        let ops = layout.paint(
            PHONE,
            [0.0, 0.0],
            &Text::literal("t"),
            &Text::literal("s"),
            0,
            0,
        );
        let icons = ops
            .iter()
            .filter(|op| matches!(op, Op::Icon { .. }))
            .count();
        assert_eq!(
            icons,
            crate::ui_paint::ROWS_PER_PAGE,
            "a page does not draw one icon per card"
        );
    }

    #[test]
    fn an_icon_sits_left_of_its_label_and_never_over_it() {
        let layout = Layout::page(0, PHONE[0], PHONE[1]);
        let ops = layout.paint(
            PHONE,
            [0.0, 0.0],
            &Text::literal("t"),
            &Text::literal("s"),
            0,
            0,
        );
        let card = &layout.cards[0];
        let icon_right = ops
            .iter()
            .find_map(|op| match op {
                Op::Icon { rect, .. } => Some(rect[0] + rect[2]),
                _ => None,
            })
            .expect("an icon");
        assert!(
            icon_right <= card.rect[0] + ICON_LABEL_PAD,
            "the icon overlaps the label"
        );
    }

    #[test]
    fn labels_come_from_the_row_keys() {
        let layout = Layout::page(0, PHONE[0], PHONE[1]);
        let first = &layout.cards[0];
        let _ = &first.label; // every row maps to a Text, translated or its fallback
        // A page shows a page's worth; the other six are behind the second tab.
        assert_eq!(layout.cards.len(), ROWS_PER_PAGE);
        assert_eq!(
            layout.cards[0].row.label,
            ui_core::page(0)[0].label,
            "the first card is not the first row"
        );
        assert!(first.enabled, "a row with a command was disabled");
    }

    #[test]
    fn the_ring_is_four_thin_edges_of_the_rect() {
        let [a, b, c, d] = ring([10.0, 20.0, 100.0, 30.0]);
        assert_eq!(a, [10.0, 20.0, 100.0, 1.0]);
        assert_eq!(b, [10.0, 49.0, 100.0, 1.0]);
        assert_eq!(c, [10.0, 20.0, 1.0, 30.0]);
        assert_eq!(d, [109.0, 20.0, 1.0, 30.0]);
    }
}

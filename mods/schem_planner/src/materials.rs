//! The materials screen: every block the schematic needs, as a grid of real item icons.
//!
//! The chat list already says *how many* stone the build wants. What it cannot do is show a
//! builder what they are looking for: `stone_brick_slab` and `stone_brick_stairs` read almost the
//! same in a chat line, and on a phone the list scrolls off the top of the screen. Litematica draws
//! a grid of the actual block icons, and that is what this is.
//!
//! The split follows the rest of the mod: this file is plain data with no host, so `cargo test`
//! covers the paging, the ordering and the counters without a client, and `ui_materials_screen`
//! turns it into the one widget the game mounts.
//!
//! Nothing here draws a triangle. The spikes that once covered every panel came from a triangle
//! fan being blended by the canvas, and the icons come from `GuiCanvas::item` — the game's own item
//! renderer — so this screen cannot reproduce that bug.

use schem_core::plan::{GatherSummary, gather};

use crate::session::Session;

/// How many icons fit across a phone panel, and how many rows of them.
///
/// A 360-pixel-wide phone at GUI scale 2 leaves 176 pixels of panel, which fits four 30-pixel
/// cells with room to breathe. Three rows keeps the grid, the counters and the tabs above the
/// fold on a 180-pixel-tall screen.
pub const COLUMNS: usize = 4;
/// Rows of icons per page.
pub const ROWS: usize = 3;
/// One page's worth of icons.
pub const PER_PAGE: usize = COLUMNS * ROWS;

/// The side of one icon cell, in GUI pixels.
pub const CELL: f32 = 30.0;
/// The gap between cells, horizontally and vertically.
pub const GAP: f32 = 3.0;

/// One material, as the screen shows it: a block id, its count, and which of it is short.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Material {
    /// The item id, `minecraft:`-prefixed, which is what the icon is resolved from.
    pub id: String,
    /// The display name, already translated by the game.
    pub name: String,
    /// How many of this block the whole scope needs.
    pub total: u64,
    /// How many the player is already carrying in a form this scope can use.
    pub carried: u64,
    /// How many are still to gather: `total - carried`, never negative.
    pub to_gather: u64,
}

impl Material {
    /// Whether there is still work left for this block.
    pub fn short(&self) -> bool {
        self.to_gather > 0
    }

    /// The line drawn under the icon: the count still needed, or a tick when there is none.
    ///
    /// A short count is what a builder wants at a glance, so it leads. When nothing is missing the
    /// cell shows the total it already covers, which is still useful to confirm a chest is enough.
    pub fn badge(&self) -> String {
        if self.short() {
            compact_count(self.to_gather)
        } else {
            format!("OK {}", compact_count(self.total))
        }
    }
}

/// Thousands as `k`, so a 12,345-block wall fits in a 30-pixel cell.
///
/// Deliberately coarse: the exact figure is in the chat list and in the tap target's name, and a
/// cell is 30 pixels wide, so `12k` is the only form that stays legible.
pub fn compact_count(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=9_999 => format!("{:.1}k", n as f64 / 1_000.0),
        _ => format!("{}k", n / 1_000),
    }
}

/// A whole page of the grid: the slice to draw, and where that slice sits in the list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PageWindow {
    /// The first index shown on this page.
    pub start: usize,
    /// One past the last index shown.
    pub end: usize,
    /// The page on show, zero-based.
    pub page: usize,
    /// How many pages the list spans, at least one even for an empty list.
    pub pages: usize,
}

/// The window `index` shows, clamped into the list.
///
/// A page number past the end lands on the last page rather than drawing an empty grid, which is
/// what a player sees after filling the last hole and letting the list shrink under them.
pub fn window(len: usize, page: usize) -> PageWindow {
    let pages = len.div_ceil(PER_PAGE).max(1);
    let page = page.min(pages - 1);
    let start = (page * PER_PAGE).min(len);
    let end = (start + PER_PAGE).min(len);
    PageWindow {
        start,
        end,
        page,
        pages,
    }
}

/// The screen's model: every material, already ordered, plus the counters the header shows.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Materials {
    /// Every row, in the order the chat list uses.
    pub rows: Vec<Material>,
    /// Total units across the scope.
    pub total_units: u64,
    /// Units the player already has in a usable form.
    pub carried_units: u64,
    /// Units still to gather.
    pub to_gather_units: u64,
    /// Distinct blocks.
    pub kinds: usize,
    /// How many distinct blocks are still short.
    pub short_kinds: usize,
}

impl Materials {
    /// Build the model for `session`, over the current layer scope or the whole build.
    ///
    /// `name_of` resolves an item id to the game's own translated name; it is passed in rather than
    /// looked up here so this function stays testable without a client.
    pub fn build(
        session: &Session,
        all_layers: bool,
        sort: schem_core::plan::MaterialSort,
        name_of: &dyn Fn(&str) -> String,
    ) -> Self {
        // The layer scope has to be built, so it is held here for the borrow below; the
        // all-layers scope is borrowed straight out of the plan, since cloning it would copy every
        // block entry of a large build for nothing.
        let layer_scope;
        let scope = if all_layers {
            session.plan.all()
        } else {
            layer_scope = session.scope();
            &layer_scope
        };
        let summary: GatherSummary = gather(
            &scope.items,
            &session.carried,
            &|id| session.items.stack_of(id),
            sort,
        );
        Self::from_summary(&summary, name_of)
    }

    /// Turn a computed summary into the screen's model. Split out so a test can drive it directly.
    pub fn from_summary(summary: &GatherSummary, name_of: &dyn Fn(&str) -> String) -> Self {
        let rows: Vec<Material> = summary
            .rows
            .iter()
            .map(|row| Material {
                id: row.item.clone(),
                name: name_of(&row.item),
                total: row.total,
                carried: row.carried,
                to_gather: row.to_gather,
            })
            .collect();
        Self {
            short_kinds: rows.iter().filter(|row| row.short()).count(),
            kinds: rows.len(),
            total_units: summary.total_units,
            carried_units: summary.useful_carried_units,
            to_gather_units: summary.to_gather_units,
            rows,
        }
    }

    /// Whether there is nothing to show, which is the case before a schematic is loaded.
    pub fn empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// The materials on `page`.
    pub fn page(&self, page: usize) -> &[Material] {
        let window = window(self.rows.len(), page);
        &self.rows[window.start..window.end]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn material(id: &str, total: u64, carried: u64) -> Material {
        Material {
            id: id.to_string(),
            name: id.to_string(),
            total,
            carried,
            to_gather: total.saturating_sub(carried),
        }
    }

    fn materials(count: usize) -> Materials {
        Materials {
            rows: (0..count)
                .map(|i| material(&format!("minecraft:block_{i}"), 10, 0))
                .collect(),
            kinds: count,
            short_kinds: count,
            ..Default::default()
        }
    }

    #[test]
    fn a_count_past_the_end_lands_on_the_last_page() {
        // Twelve cells a page, so twenty rows are two pages and page 99 lands on the second.
        let window = window(20, 99);
        assert_eq!(window.page, 1, "twenty rows are two pages at four by three");
        assert_eq!(window.start, PER_PAGE);
        assert_eq!(window.end, 20);
    }

    #[test]
    fn an_empty_list_still_has_one_page() {
        let window = window(0, 0);
        assert_eq!(window.pages, 1);
        assert_eq!((window.start, window.end), (0, 0));
        assert!(materials(0).empty());
    }

    #[test]
    fn every_page_holds_the_same_number_of_cells() {
        assert_eq!(PER_PAGE, COLUMNS * ROWS);
        let full = materials(PER_PAGE * 2);
        assert_eq!(full.page(0).len(), PER_PAGE);
        assert_eq!(full.page(1).len(), PER_PAGE);
    }

    #[test]
    fn the_last_page_holds_only_what_is_left() {
        let list = materials(PER_PAGE + 2);
        assert_eq!(list.page(1).len(), 2);
    }

    #[test]
    fn a_material_with_nothing_missing_is_not_short() {
        let done = material("minecraft:stone", 100, 100);
        assert!(!done.short());
        assert_eq!(done.badge(), "OK 100");
        let short = material("minecraft:stone", 100, 40);
        assert!(short.short());
        assert_eq!(short.badge(), "60");
    }

    #[test]
    fn carrying_more_than_needed_is_never_a_negative_count() {
        let over = material("minecraft:stone", 10, 25);
        assert_eq!(over.to_gather, 0);
        assert!(!over.short());
    }

    #[test]
    fn a_big_count_stays_legible_in_a_thirty_pixel_cell() {
        assert_eq!(compact_count(999), "999");
        assert_eq!(compact_count(1_000), "1.0k");
        assert_eq!(compact_count(12_345), "12k");
        assert_eq!(compact_count(0), "0");
    }

    #[test]
    fn the_summary_counters_come_from_the_rows() {
        let summary = GatherSummary {
            rows: Vec::new(),
            total_units: 500,
            useful_carried_units: 200,
            to_gather_units: 300,
            ..Default::default()
        };
        let built = Materials::from_summary(&summary, &|id| id.to_string());
        assert_eq!(built.total_units, 500);
        assert_eq!(built.carried_units, 200);
        assert_eq!(built.to_gather_units, 300);
        assert!(built.empty());
    }
}

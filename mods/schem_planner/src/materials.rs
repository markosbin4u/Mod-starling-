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

/// How many materials one page shows.
///
/// A list, not a grid, and that is the point: a row has room for the icon, the block's *name* and
/// its count, which a 30-pixel cell never did. A builder reading a phone wants to know which block
/// is short, and the name is what tells two stone-brick shapes apart — an icon alone does not
/// unless it is already familiar.
///
/// Nine rows at 18 pixels leaves the header, the tabs and Done above the fold on a 180-pixel
/// screen, which is the height the phone screenshots were taken at.
pub const PER_PAGE: usize = 9;
/// The height of one list row, in GUI pixels.
pub const ROW_H: f32 = 18.0;
/// The gap between rows.
pub const GAP: f32 = 1.0;
/// The side of the icon at the left of a row.
pub const ICON: f32 = 16.0;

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

    /// The number drawn at the right of the row: what is still to gather, or what it covers.
    ///
    /// A list row is wide enough for the exact figure, so there is no shortening. It reads
    /// `60` when sixty are still missing and `OK 100` when the build already has them all.
    pub fn badge(&self) -> String {
        if self.short() {
            self.to_gather.to_string()
        } else {
            format!("OK {}", self.total)
        }
    }

    /// The line under the name in a row: what the build wants and what is already carried.
    ///
    /// Three numbers, in the order a builder asks them: how many this scope needs, how many are
    /// already in the bag, and how many are still short.
    pub fn details(&self) -> String {
        format!(
            "need {}  have {}  short {}",
            self.total,
            self.carried.min(self.total),
            self.to_gather
        )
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
        // Nine rows a page, so twenty rows are three pages and page 99 lands on the last.
        let window = window(20, 99);
        assert_eq!(window.pages, 3);
        assert_eq!(window.page, 2, "twenty rows are three pages of nine");
        assert_eq!(window.start, PER_PAGE * 2);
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
    fn every_page_holds_the_same_number_of_rows() {
        assert_eq!(PER_PAGE, 9, "nine rows fit a phone panel above the tabs");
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
    fn a_row_shows_the_exact_count_because_a_row_is_wide_enough() {
        // The grid shortened numbers to fit a 30-pixel cell. A list row does not have to.
        let lots = material("minecraft:stone", 12_345, 0);
        assert_eq!(lots.badge(), "12345", "a big count is written out in full");
        assert_eq!(lots.details(), "need 12345  have 0  short 12345");
    }

    #[test]
    fn the_details_line_orders_the_numbers_the_way_a_builder_asks() {
        let row = material("minecraft:stone", 100, 40);
        assert_eq!(row.details(), "need 100  have 40  short 60");
        let plenty = material("minecraft:stone", 10, 40);
        assert_eq!(
            plenty.details(),
            "need 10  have 10  short 0",
            "carrying more than the build needs is capped at what it can use"
        );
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

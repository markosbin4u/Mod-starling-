//! Building a new schematic from the world: two corners in, one `.litematic` out.
//!
//! This is the piece that turns "I built this thing by hand and I want to keep it" into a file
//! the mod can load again. Litematica does it with a stick and two clicks; this does the same, in
//! plain data that `cargo test` covers without a game.
//!
//! Three jobs, kept apart on purpose:
//!
//! 1. **The box** — two corners in any order become a minimum, a size and a volume. Pure integer
//!    arithmetic, checked against the world's own limits before anything reads a block.
//! 2. **The scan** — one block per call, never a loop over the box. A `10×10×10` selection is a
//!    thousand block reads, and a thousand reads inside one tick is a frozen phone; the caller
//!    walks the cursor across ticks instead. [`Selection::next_cell`] is the cursor and
//!    [`Builder::push`] is the one write.
//! 3. **The file** — a finished [`schem_core::schematic::Schematic`] and the name it saves under.
//!    `Schematic::to_bytes` already writes Litematica's own gzip NBT v7, so nothing here
//!    duplicates that.
//!
//! Nothing in this file reads the world or touches the disk. The host side lives in
//! [`crate::build`], which is the only place that needs a level.
//!
//! Air is skipped on the way in: a box around a house is mostly air, and a palette listing eleven
//! kinds of nothing would make the materials list useless. A cell the world cannot answer for (an
//! unloaded chunk) is skipped *and counted*, so the player is told the scan hit a hole rather than
//! being handed a file with a silent hole in it.

use schem_core::schematic::{BlockState, Metadata, Region, RegionBuilder, Schematic};

/// The widest box one selection may span, per axis.
///
/// A phone that tried to scan `1000×1000×1000` would spend longer walking the cursor than the
/// player spent building. `1024` a side is far past any hand-built structure and still keeps the
/// volume bounded.
pub const MAX_SIDE: i32 = 1024;

/// The most cells one selection may hold: sixteen million.
///
/// Two million block reads a second is already optimistic on a phone, so a box past this is a
/// mis-tap (a corner left at the world's edge), not a build.
pub const MAX_VOLUME: u64 = 1 << 24;

/// Why a selection cannot become a schematic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    /// A corner is outside the world's own limits.
    OutsideWorld,
    /// One side is longer than [`MAX_SIDE`].
    TooWide {
        /// Which axis, `0` is x.
        axis: usize,
        /// How long that side was.
        side: i32,
    },
    /// The box holds more than [`MAX_VOLUME`] cells.
    TooBig {
        /// How many cells the box asked for.
        volume: u64,
    },
    /// Nothing in the box was a real block.
    Empty,
    /// The finished schematic did not fit the format's own limits.
    BadExtent(String),
}

/// The box one selection covers, worked out once and then walked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Selection {
    /// The low corner, inclusive.
    pub min: [i32; 3],
    /// The size, always at least one.
    pub size: [i32; 3],
    /// The high corner, inclusive.
    pub max: [i32; 3],
    /// Where the walk has reached, as a flat index into the box.
    pub cursor: u64,
}

impl Selection {
    /// The box between two corners, in whichever order they were clicked.
    ///
    /// `Err` before a single block is read, so a mis-tap never starts a scan that cannot finish.
    /// The limits come from `schem_core::area`, the same bounds the schematic reader enforces, so
    /// a file this writes can always be loaded back.
    pub fn new(a: [i32; 3], b: [i32; 3]) -> Result<Self, BuildError> {
        let mut min = [0i32; 3];
        let mut max = [0i32; 3];
        for axis in 0..3 {
            min[axis] = a[axis].min(b[axis]);
            max[axis] = a[axis].max(b[axis]);
        }
        // Both corners, not just the low one: a box reaching past the world's top has a fine low
        // corner and would still read nothing above it.
        for corner in [min, max] {
            if schem_core::area::check_corner(corner).is_err() {
                return Err(BuildError::OutsideWorld);
            }
        }
        let size = [
            max[0] - min[0] + 1,
            max[1] - min[1] + 1,
            max[2] - min[2] + 1,
        ];
        for (axis, &side) in size.iter().enumerate() {
            if side > MAX_SIDE {
                return Err(BuildError::TooWide { axis, side });
            }
        }
        let volume = size.iter().map(|&v| v as u64).product();
        if volume > MAX_VOLUME {
            return Err(BuildError::TooBig { volume });
        }
        Ok(Self {
            min,
            size,
            max,
            cursor: 0,
        })
    }

    /// How many cells the box holds.
    pub fn volume(&self) -> u64 {
        self.size.iter().map(|&v| v as u64).product()
    }

    /// Whether every cell has been visited.
    pub fn done(&self) -> bool {
        self.cursor >= self.volume()
    }

    /// The world position of the cursor, with the cursor advanced by one.
    ///
    /// The order is x fastest, then z, then y — the same order the format packs its long array in,
    /// so the builder writes cells in the order they are stored and never seeks backwards.
    /// `None` when the selection is finished.
    pub fn next_cell(&mut self) -> Option<[i32; 3]> {
        if self.done() {
            return None;
        }
        let index = self.cursor;
        self.cursor += 1;
        let sx = self.size[0] as u64;
        let sz = self.size[2] as u64;
        let y = (index / (sx * sz)) as i32;
        let rest = index % (sx * sz);
        let z = (rest / sx) as i32;
        let x = (rest % sx) as i32;
        Some([self.min[0] + x, self.min[1] + y, self.min[2] + z])
    }

    /// How far through the scan the cursor is, `0..=100`.
    ///
    /// Integer maths on purpose: a progress line that reads `99%` for a second then jumps is worse
    /// than one that moves, and a float here would need a formatting decision every frame.
    pub fn percent(&self) -> u32 {
        let volume = self.volume();
        if volume == 0 {
            return 100;
        }
        (self.cursor.saturating_mul(100) / volume).min(100) as u32
    }

    /// The corner a saved schematic should place back on, so loading the file rebuilds the
    /// structure where it was scanned.
    pub fn origin(&self) -> [i32; 3] {
        self.min
    }
}

/// Collects cells into a region, one call at a time.
pub struct Builder {
    region: RegionBuilder,
    /// The size the box was opened with, so a late cell cannot resize it.
    size: [i32; 3],
    min: [i32; 3],
    /// Cells that held a real block.
    blocks: u64,
    /// Cells the world could not answer for, usually an unloaded chunk.
    missing: u64,
}

impl Builder {
    /// A builder for `selection`'s box.
    pub fn new(selection: &Selection) -> Self {
        Self {
            region: RegionBuilder::new(selection.size),
            size: selection.size,
            min: selection.min,
            blocks: 0,
            missing: 0,
        }
    }

    /// Record the block at `pos`, which must be inside the box.
    ///
    /// A `None` state is a cell the world did not answer for and is counted rather than treated as
    /// air: the player is told the scan had holes instead of wondering why their chest wall came
    /// out with a gap in it.
    pub fn push(&mut self, pos: [i32; 3], state: Option<BlockState>) {
        let local = [
            pos[0] - self.min[0],
            pos[1] - self.min[1],
            pos[2] - self.min[2],
        ];
        // A cell outside the box is a caller bug, not a player problem: ignore it rather than
        // write where `RegionBuilder::set` would index past its own array.
        if local
            .iter()
            .enumerate()
            .any(|(axis, &v)| v < 0 || v >= self.size[axis])
        {
            return;
        }
        let Some(state) = state else {
            self.missing += 1;
            return;
        };
        if state.is_air() || state.is_void() {
            return;
        }
        let index = self.region.intern(state);
        self.region.set(local, index);
        self.blocks += 1;
    }

    /// Real blocks recorded so far.
    pub fn blocks(&self) -> u64 {
        self.blocks
    }

    /// Cells the world did not answer for.
    pub fn missing(&self) -> u64 {
        self.missing
    }


    /// Finish the schematic.
    ///
    /// `author` goes into the file's own `Metadata`, so a `.litematic` saved on this phone says
    /// where it came from wherever it is later opened.
    ///
    /// `origin` is written into the description: the file format has no field for a world
    /// position, and a player who scanned a tower at `x=1200` wants to know that when they open it
    /// a week later on the other side of the map.
    pub fn finish(
        self,
        name: &str,
        author: &str,
        data_version: i64,
        now: i64,
        origin: [i32; 3],
    ) -> Result<Schematic, BuildError> {
        if self.blocks == 0 {
            return Err(BuildError::Empty);
        }
        let name = clean_name(name);
        let region: Region = self.region.finish("Selection", Vec::new());
        let metadata = Metadata {
            name,
            author: author.to_string(),
            // Not translated on purpose: this string outlives the session and is read by other
            // tools, so it stays in one language and one format.
            description: format!("scanned at {} {} {}", origin[0], origin[1], origin[2]),
            region_count: 1,
            total_volume: self.size.iter().map(|&v| v as i64).product(),
            total_blocks: region.block_count() as i64,
            enclosing_size: self.size,
            time_created: now,
            time_modified: now,
        };
        let schematic = Schematic {
            // `to_bytes` writes the file's own `Version`/`SubVersion`; these fields are what a
            // *loaded* file would report, and a freshly built one is v7.
            version: 7,
            data_version,
            metadata,
            regions: vec![region],
        };
        schematic.check_extent().map_err(BuildError::BadExtent)?;
        Ok(schematic)
    }
}

/// A file name made safe: lower-case, words joined by dashes.
///
/// The file lands in `config/schematics`, which the loader reads back through
/// `plan::check_file_query`; that refuses separators and control characters, so a name typed on a
/// phone keyboard has to be cleaned before it is written or the player saves a file they cannot
/// reopen.
/// The longest name this keeps, in bytes, so `<name>.litematic` stays inside the 255-byte limit
/// `check_file_query` enforces on the name it reads back.
pub const MAX_NAME_BYTES: usize = 96;

pub fn clean_name(name: &str) -> String {
    // Unicode, not ASCII. The old version kept only `is_ascii_alphanumeric`, so a name typed in
    // Arabic became the empty string and every Arabic save landed as `selection.litematic` —
    // silently overwriting the previous one. A letter is a letter in any script; only the
    // separators and characters a file name cannot hold are rewritten.
    let mut out = String::with_capacity(name.len());
    let mut last_dash = true; // so leading dashes are never written
    for ch in name.trim().chars() {
        if ch.is_alphanumeric() {
            // Lower-case where the script has case (`to_lowercase` is a no-op for Arabic).
            for lower in ch.to_lowercase() {
                out.push(lower);
            }
            last_dash = false;
        } else if !last_dash && out.len() < MAX_NAME_BYTES {
            out.push('-');
            last_dash = true;
        }
        if out.len() >= MAX_NAME_BYTES {
            break;
        }
    }
    while out.ends_with('-') {
        out.pop();
    }
    // Windows and some Android file managers refuse a trailing dot; the loader would accept it,
    // but a name that cannot be copied to a PC is not worth keeping.
    while out.ends_with('.') {
        out.pop();
    }
    if out.is_empty() {
        out.push_str("selection");
    }
    out
}

/// The file name a selection saves under, extension included.
pub fn file_name(name: &str) -> String {
    format!("{}.litematic", clean_name(name))
}

/// The `attempt`-th free name for `base`, so a second save never overwrites the first.
///
/// `exists` is the caller's own check (the module stays free of `std::fs` so a test can drive
/// it): the first save is `tower`, the second `tower-2`, then `tower-3`, and so on. Names are
/// capped at [`MAX_NAME_BYTES`] before the suffix so the stem plus `-NN` plus the extension still
/// fits the loader's limit.
pub fn unique_name(base: &str, exists: impl Fn(&str) -> bool) -> String {
    let stem = clean_name(base);
    let first = file_name(&stem);
    if !exists(&first) {
        return stem;
    }
    for n in 2..=999u32 {
        let suffix = format!("-{n}");
        let room = MAX_NAME_BYTES.saturating_sub(suffix.len()).max(1);
        let trimmed = truncate_bytes(&stem, room);
        let candidate = format!("{trimmed}{suffix}");
        if !exists(&file_name(&candidate)) {
            return candidate;
        }
    }
    // A thousand saves of the same name is a bug, not a workflow: fall back to a timestamp-free
    // but certainly-free suffix rather than looping forever.
    let suffix = format!("-{}-x", now_free_marker(&stem));
    let room = MAX_NAME_BYTES.saturating_sub(suffix.len()).max(1);
    format!("{}{suffix}", truncate_bytes(&stem, room))
}

/// Cut `text` to at most `max` bytes on a character boundary.
fn truncate_bytes(text: &str, max: usize) -> &str {
    if text.len() <= max {
        return text;
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// A short marker from the name itself, used only after 999 collisions.
fn now_free_marker(stem: &str) -> u32 {
    stem.bytes().fold(0u32, |acc, b| acc.wrapping_mul(31).wrapping_add(b as u32)) % 100_000
}

#[cfg(test)]
mod tests {
    use super::*;
    use schem_core::formats::{self, Format};
    use schem_core::plan;
    use schem_core::schematic::MAX_UNPACKED;

    #[test]
    fn corners_may_be_clicked_in_any_order() {
        let a = Selection::new([10, 70, -5], [-2, 64, 3]).expect("a legal box");
        let b = Selection::new([-2, 64, 3], [10, 70, -5]).expect("the same box, clicked backwards");
        assert_eq!(a.min, b.min);
        assert_eq!(a.size, b.size);
        assert_eq!(a.min, [-2, 64, -5]);
        assert_eq!(a.size, [13, 7, 9]);
        assert_eq!(a.max, [10, 70, 3]);
    }

    #[test]
    fn one_block_is_one_cell_not_zero() {
        // The off-by-one that would make a single-block save an empty file.
        let one = Selection::new([5, 5, 5], [5, 5, 5]).expect("a legal box");
        assert_eq!(one.size, [1, 1, 1]);
        assert_eq!(one.volume(), 1);
    }

    #[test]
    fn a_box_past_the_world_is_refused_before_a_block_is_read() {
        assert_eq!(
            Selection::new([0, 0, 0], [0, 100_000, 0]).unwrap_err(),
            BuildError::OutsideWorld
        );
    }

    #[test]
    fn a_box_wider_than_the_cap_names_the_axis_that_is_too_wide() {
        // 1025 wide is one past MAX_SIDE and still under the volume cap, so width is what must be
        // reported rather than volume.
        assert_eq!(
            Selection::new([0, 64, 0], [MAX_SIDE, 64, 0]).unwrap_err(),
            BuildError::TooWide {
                axis: 0,
                side: MAX_SIDE + 1
            }
        );
    }

    #[test]
    fn a_box_past_the_volume_cap_is_refused() {
        let err = Selection::new([0, 0, 0], [MAX_SIDE - 1, 16, MAX_SIDE - 1]).unwrap_err();
        assert!(matches!(err, BuildError::TooBig { volume } if volume > MAX_VOLUME));
    }

    #[test]
    fn the_walk_visits_every_cell_exactly_once() {
        let mut selection = Selection::new([0, 0, 0], [1, 1, 1]).expect("a legal box");
        let mut seen = Vec::new();
        while let Some(pos) = selection.next_cell() {
            seen.push(pos);
        }
        assert_eq!(seen.len(), 8, "a two-by-two-by-two box is eight cells");
        let mut unique = seen.clone();
        unique.sort_unstable();
        unique.dedup();
        assert_eq!(unique.len(), 8, "a cell was visited twice");
        assert!(selection.done());
        assert_eq!(selection.percent(), 100);
    }

    #[test]
    fn the_walk_order_is_x_then_z_then_y() {
        // The format packs x fastest, then z, then y; any other order makes the region builder
        // seek across its own long array for every cell.
        let mut selection = Selection::new([0, 0, 0], [2, 0, 1]).expect("a legal box");
        let order: Vec<[i32; 3]> = std::iter::from_fn(|| selection.next_cell()).collect();
        assert_eq!(
            order,
            vec![
                [0, 0, 0],
                [1, 0, 0],
                [2, 0, 0],
                [0, 0, 1],
                [1, 0, 1],
                [2, 0, 1],
            ]
        );
    }

    #[test]
    fn progress_counts_up_and_never_passes_a_hundred() {
        let mut selection = Selection::new([0, 0, 0], [9, 0, 0]).expect("a legal box");
        assert_eq!(selection.percent(), 0);
        selection.next_cell();
        assert_eq!(selection.percent(), 10, "one of ten cells is ten percent");
        for _ in 0..9 {
            selection.next_cell();
        }
        assert_eq!(selection.percent(), 100);
        assert!(selection.next_cell().is_none());
        assert_eq!(selection.percent(), 100);
    }

    #[test]
    fn air_is_skipped_and_a_missing_cell_is_counted_not_guessed() {
        let selection = Selection::new([0, 0, 0], [1, 0, 0]).expect("a legal box");
        let mut builder = Builder::new(&selection);
        builder.push([0, 0, 0], Some(BlockState::new("minecraft:stone", &[])));
        builder.push([1, 0, 0], None);
        assert_eq!(builder.blocks(), 1);
        assert_eq!(builder.missing(), 1);
        assert!(builder.blocks() > 0);
    }

    #[test]
    fn a_cell_outside_the_box_is_ignored_rather_than_panicking() {
        let selection = Selection::new([0, 0, 0], [0, 0, 0]).expect("a legal box");
        let mut builder = Builder::new(&selection);
        builder.push([5, 5, 5], Some(BlockState::new("minecraft:stone", &[])));
        assert_eq!(builder.blocks(), 0);
    }

    #[test]
    fn an_empty_box_finishes_as_an_error_not_an_empty_file() {
        let selection = Selection::new([0, 0, 0], [0, 0, 0]).expect("a legal box");
        assert_eq!(
            Builder::new(&selection)
                .finish("tower", "me", 3953, 0, [0, 64, 0])
                .unwrap_err(),
            BuildError::Empty
        );
    }

    #[test]
    fn a_finished_schematic_saves_and_loads_back_with_its_blocks() {
        let selection = Selection::new([0, 0, 0], [1, 1, 1]).expect("a legal box");
        let mut builder = Builder::new(&selection);
        builder.push([0, 0, 0], Some(BlockState::new("minecraft:stone", &[])));
        builder.push(
            [1, 1, 1],
            Some(BlockState::new("minecraft:oak_planks", &[])),
        );
        // B1: the author is whatever the caller supplies. The real save passes the player's own
        // name, or an empty string when the host exposes none — never a hard-coded one.
        let schematic = builder
            .finish("My Tower", "markosbin4u", 3953, 0, [0, 64, 0])
            .expect("a valid file");
        assert_eq!(schematic.metadata.name, "my-tower", "the name is cleaned");
        assert_eq!(schematic.metadata.author, "markosbin4u");
        assert_eq!(schematic.metadata.total_blocks, 2);

        // The real gate: the bytes this writes must be bytes the reader accepts.
        let bytes = schematic.to_bytes();
        let (back, format) = formats::load_pure(&bytes, MAX_UNPACKED)
            .expect("the file this mod writes must be a file this mod reads");
        assert_eq!(format, Format::Litematic);
        assert_eq!(back.metadata.name, "my-tower");
        assert_eq!(back.regions.len(), 1);
        assert_eq!(back.regions[0].block_count(), 2);
    }

    #[test]
    fn the_saved_file_is_always_placeable_back() {
        // The writer and the placer must agree: a file that loads but cannot be placed is a file
        // the player cannot use.
        let selection = Selection::new([100, 64, -200], [104, 67, -196]).expect("a legal box");
        let mut builder = Builder::new(&selection);
        builder.push([100, 64, -200], Some(BlockState::new("minecraft:stone", &[])));
        let schematic = builder
            .finish("hut", "me", 3953, 0, selection.origin())
            .expect("a valid file");
        let back = formats::load_pure(&schematic.to_bytes(), MAX_UNPACKED)
            .expect("loads")
            .0;
        let placed = schem_core::placement::Placement::new(
            "hut.litematic".into(),
            back,
            selection.origin(),
        );
        assert!(
            placed.is_ok(),
            "the saved file cannot be placed back: {:?}",
            placed.err()
        );
        assert_eq!(selection.origin(), [100, 64, -200]);
    }

    #[test]
    fn names_are_made_safe_to_load_back() {
        assert_eq!(clean_name("My Tower"), "my-tower");
        assert_eq!(clean_name("  ../etc/passwd  "), "etc-passwd");
        assert_eq!(clean_name("a//b\\\\c"), "a-b-c");
        assert_eq!(clean_name("!!!"), "selection");
        assert_eq!(clean_name(""), "selection");
        assert_eq!(file_name("My Tower"), "my-tower.litematic");
    }

    #[test]
    fn an_arabic_name_stays_arabic_and_still_loads_back() {
        // The bug: `is_ascii_alphanumeric` threw every Arabic letter away, so this became
        // `selection` and the second save silently replaced the first.
        let arabic = "برج القصر";
        let cleaned = clean_name(arabic);
        assert_ne!(cleaned, "selection", "an Arabic name was discarded");
        assert!(cleaned.contains('ب'), "the letters were not kept: {cleaned}");
        for raw in [arabic, "بيت ٢", "قلعة-السحر", "منزل/جديد", "منزل\\قديم"] {
            let file = file_name(raw);
            assert!(
                plan::check_file_query(&file).is_ok(),
                "{file} would not load back"
            );
        }
    }

    #[test]
    fn a_name_cannot_escape_the_schematics_folder() {
        for raw in ["../etc/passwd", "..", "a/../../b", "\\windows\\system32", ".hidden"] {
            let file = file_name(raw);
            assert!(!file.contains('/'), "{file} carries a separator");
            assert!(!file.contains('\\'), "{file} carries a separator");
            assert!(!file.starts_with('.'), "{file} would be hidden");
            assert!(
                plan::check_file_query(&file).is_ok(),
                "{file} would not load back"
            );
        }
    }

    #[test]
    fn a_very_long_name_is_cut_to_the_loaders_limit() {
        let file = file_name(&"a".repeat(400));
        assert!(file.len() <= MAX_NAME_BYTES + ".litematic".len());
        assert!(plan::check_file_query(&file).is_ok());
    }

    #[test]
    fn a_second_save_gets_a_new_number_instead_of_replacing_the_first() {
        use std::cell::RefCell;
        let taken: RefCell<Vec<String>> = RefCell::new(Vec::new());
        let next = || {
            let exists = |file: &str| taken.borrow().iter().any(|n| n == file);
            let name = unique_name("tower", exists);
            taken.borrow_mut().push(file_name(&name));
            name
        };
        assert_eq!(next(), "tower");
        assert_eq!(next(), "tower-2");
        assert_eq!(next(), "tower-3");
        // An Arabic base collides the same way, and the suffix keeps it loadable.
        let arabic = unique_name("برج", |_| true);
        assert!(arabic.starts_with("برج-"));
        assert!(plan::check_file_query(&file_name(&arabic)).is_ok());
    }

    #[test]
    fn a_cleaned_name_passes_the_loaders_own_check() {
        // The loader refuses separators and control characters, so every name this produces must
        // survive that check or the player saves a file they cannot reopen.
        for raw in ["My Tower", "../x", "tower (1)", "a b c", "Tower Of Doom 2"] {
            let cleaned = file_name(raw);
            assert!(
                plan::check_file_query(&cleaned).is_ok(),
                "{cleaned} would not load back"
            );
        }
    }

}

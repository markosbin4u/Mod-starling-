//! Waypoints and saved levels: a tiny, ordered, plain-text store kept in the mod's own config
//! folder.
//!
//! One record per line, tab separated. The file is read when a world opens and written only
//! when the player adds, renames, removes or saves something, never on a tick.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// A named point in one dimension.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Waypoint {
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub name: String,
    pub argb: u32,
}

/// Everything the map knows, keyed by dimension and then by name (`BTreeMap` keeps the list
/// stable between runs without a sort at draw time).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Book {
    dims: BTreeMap<String, BTreeMap<String, Waypoint>>,
    /// Saved Y levels per dimension, most recently added last, as `(name, y)`.
    levels: BTreeMap<String, Vec<(String, i32)>>,
}

/// Largest name the picker accepts, in characters.
pub const MAX_NAME: usize = 24;
/// Most waypoints one world may hold, so the file and the HUD stay small on a phone.
pub const MAX_POINTS: usize = 128;
/// Most saved Y levels one dimension may hold.
pub const MAX_LEVELS: usize = 8;

impl Book {
    /// One point by name, when the book holds it.
    #[cfg(test)]
    pub fn get(&self, dimension: &str, name: &str) -> Option<&Waypoint> {
        self.dims.get(dimension)?.get(name)
    }

    /// How many points one dimension holds.
    #[cfg(test)]
    pub fn len(&self, dimension: &str) -> usize {
        self.dims.get(dimension).map_or(0, BTreeMap::len)
    }

    /// Whether one dimension holds no points at all.
    #[cfg(test)]
    pub fn is_empty(&self, dimension: &str) -> bool {
        self.dims.get(dimension).map_or(true, BTreeMap::is_empty)
    }

    /// The level cycling list: the base slice first (`None`), then each saved Y.
    #[cfg(test)]
    pub fn level_list(&self, dimension: &str) -> Vec<(String, Option<i32>)> {
        let mut out = vec![("Surface".to_string(), None)];
        for (label, y) in self.levels(dimension) {
            out.push((label.clone(), Some(*y)));
        }
        out
    }

    /// The next entry of [`Self::level_list`] after `current`, or `None` to wrap to the surface.
    #[cfg(test)]
    pub fn next_level(&self, dimension: &str, current: Option<i32>) -> Option<i32> {
        let levels = self.levels(dimension);
        let slot = levels
            .iter()
            .position(|(_, y)| Some(*y) == current)
            .map(|index| index + 1)
            .unwrap_or(0);
        levels.get(slot).map(|(_, y)| *y)
    }

    /// Points of one dimension, in name order.
    pub fn list(&self, dimension: &str) -> impl Iterator<Item = &Waypoint> {
        self.dims.get(dimension).into_iter().flat_map(|d| d.values())
    }

    /// Add or replace a point. Returns `false` (and changes nothing) for a name that does not
    /// survive [`clean_name`] or when a new point would pass [`MAX_POINTS`].
    pub fn insert(&mut self, dimension: &str, mut wp: Waypoint) -> bool {
        let Some(name) = clean_name(&wp.name) else {
            return false;
        };
        wp.name = name.clone();
        let dim = self.dims.entry(dimension.to_string()).or_default();
        if !dim.contains_key(&name) && dim.len() >= MAX_POINTS {
            return false;
        }
        dim.insert(name, wp);
        true
    }

    /// Delete a point. Returns whether it existed.
    pub fn remove(&mut self, dimension: &str, name: &str) -> bool {
        let Some(dim) = self.dims.get_mut(dimension) else {
            return false;
        };
        let removed = dim.remove(name).is_some();
        if dim.is_empty() {
            self.dims.remove(dimension);
        }
        removed
    }

    /// Saved Y levels of one dimension, in the order they were added.
    pub fn levels(&self, dimension: &str) -> &[(String, i32)] {
        self.levels
            .get(dimension)
            .map(Vec::as_slice)
            .unwrap_or_default()
    }

    /// Save a Y level under `label`, replacing an existing level with the same Y. Returns
    /// `false` when the label is unusable or the list is full and the Y is new.
    pub fn save_level(&mut self, dimension: &str, label: &str, y: i32) -> bool {
        let Some(name) = clean_name(label) else {
            return false;
        };
        let levels = self.levels.entry(dimension.to_string()).or_default();
        if let Some(slot) = levels.iter_mut().find(|(_, level_y)| *level_y == y) {
            slot.0 = name;
            return true;
        }
        if levels.len() >= MAX_LEVELS {
            return false;
        }
        levels.push((name, y));
        true
    }

    /// Remove the saved Y level at `y`. Returns whether it existed.
    pub fn remove_level(&mut self, dimension: &str, y: i32) -> bool {
        let Some(levels) = self.levels.get_mut(dimension) else {
            return false;
        };
        let before = levels.len();
        levels.retain(|(_, level_y)| *level_y != y);
        let removed = levels.len() != before;
        if levels.is_empty() {
            self.levels.remove(dimension);
        }
        removed
    }

}

/// Trim, collapse inner spaces and refuse empty or over-long names. The result is what the
/// book stores and what the picker shows, so a lookup never depends on stray spaces.
pub fn clean_name(raw: &str) -> Option<String> {
    let collapsed = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let len = collapsed.chars().count();
    if len == 0 || len > MAX_NAME {
        return None;
    }
    Some(collapsed)
}

/// Parse the whole file. Unknown or malformed lines are skipped instead of failing the load,
/// so one bad edit never hides the rest of the player's points.
pub fn parse(text: &str) -> Book {
    let mut book = Book::default();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split('\t');
        let (Some(kind), Some(dim)) = (parts.next(), parts.next()) else {
            continue;
        };
        match kind {
            "W" => {
                let (Some(x), Some(y), Some(z), Some(argb), Some(name)) = (
                    parts.next(),
                    parts.next(),
                    parts.next(),
                    parts.next(),
                    parts.next(),
                ) else {
                    continue;
                };
                let (Ok(x), Ok(y), Ok(z), Ok(argb)) =
                    (x.parse(), y.parse(), z.parse(), u32::from_str_radix(argb, 16))
                else {
                    continue;
                };
                book.insert(
                    dim,
                    Waypoint {
                        x,
                        y,
                        z,
                        name: name.to_string(),
                        argb,
                    },
                );
            }
            "Y" => {
                let (Some(y), Some(label)) = (parts.next(), parts.next()) else {
                    continue;
                };
                if let Ok(y) = y.parse::<i32>() {
                    book.save_level(dim, label, y);
                }
            }
            _ => {}
        }
    }
    book
}

/// Write the book back in [`parse`]'s format, sorted so the file only changes when the records
/// change.
pub fn render(book: &Book) -> String {
    let mut out = String::from("# atlas_map v1: W\tdimension\tx\ty\tz\targb\tname / Y\tdimension\ty\tlabel\n");
    for (dim, points) in &book.dims {
        for wp in points.values() {
            out.push_str("W\t");
            out.push_str(dim);
            out.push('\t');
            out.push_str(&wp.x.to_string());
            out.push('\t');
            out.push_str(&wp.y.to_string());
            out.push('\t');
            out.push_str(&wp.z.to_string());
            out.push('\t');
            out.push_str(&format!("{:08X}", wp.argb));
            out.push('\t');
            out.push_str(&wp.name);
            out.push('\n');
        }
    }
    for (dim, levels) in &book.levels {
        for (label, y) in levels {
            out.push_str("Y\t");
            out.push_str(dim);
            out.push('\t');
            out.push_str(&y.to_string());
            out.push('\t');
            out.push_str(label);
            out.push('\n');
        }
    }
    out
}

/// The file this world's records live in.
pub fn path(config_dir: &Path, world: &str) -> PathBuf {
    let safe: String = world
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    config_dir.join("atlas_map").join(format!("{safe}.tsv"))
}

/// Read the book, or an empty one when the file is missing or unreadable.
pub fn load(path: &Path) -> Book {
    fs::read_to_string(path).map(|t| parse(&t)).unwrap_or_default()
}

/// Save the book, creating the folder first. Returns whether the file was written.
pub fn save(path: &Path, book: &Book) -> bool {
    if let Some(dir) = path.parent()
        && fs::create_dir_all(dir).is_err()
    {
        return false;
    }
    fs::write(path, render(book)).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wp(name: &str, x: i32) -> Waypoint {
        Waypoint {
            x,
            y: 64,
            z: 0,
            name: name.to_string(),
            argb: 0xFF33_88FF,
        }
    }

    #[test]
    fn names_are_trimmed_and_bounded() {
        assert_eq!(clean_name("  Base   Camp "), Some("Base Camp".into()));
        assert_eq!(clean_name("   "), None);
        assert_eq!(clean_name(&"a".repeat(MAX_NAME)), Some("a".repeat(MAX_NAME)));
        assert_eq!(clean_name(&"a".repeat(MAX_NAME + 1)), None);
    }

    #[test]
    fn round_trip_keeps_every_point() {
        let mut book = Book::default();
        assert!(book.insert("minecraft:overworld", wp("Base", 10)));
        assert!(book.insert("minecraft:overworld", wp("Mine", -30)));
        assert!(book.insert("minecraft:the_nether", wp("Portal", 3)));
        assert!(book.save_level("minecraft:overworld", "Cave", -12));
        let text = render(&book);
        let back = parse(&text);
        assert_eq!(back, book);
        assert_eq!(back.len("minecraft:overworld"), 2);
        assert_eq!(back.get("minecraft:overworld", "Mine").unwrap().x, -30);
        assert_eq!(back.levels("minecraft:overworld"), [("Cave".to_string(), -12)]);
    }

    #[test]
    fn replacing_a_point_by_name_never_grows_the_list() {
        let mut book = Book::default();
        assert!(book.insert("d", wp("Home", 1)));
        assert!(book.insert("d", wp("Home", 2)));
        assert_eq!(book.len("d"), 1);
        assert_eq!(book.get("d", "Home").unwrap().x, 2);
    }

    #[test]
    fn the_list_is_capped_and_names_reject_cleanly() {
        let mut book = Book::default();
        for i in 0..MAX_POINTS {
            assert!(book.insert("d", wp(&format!("p{i}"), i as i32)));
        }
        assert!(!book.insert("d", wp("one-too-many", 0)));
        assert!(!book.insert("d", wp("  ", 0)));
    }

    #[test]
    fn broken_lines_do_not_hide_the_good_ones() {
        let text = concat!(
            "# header\n",
            "\n",
            "W\tminecraft:overworld\t1\t2\t3\tFF00FF00\tGood\n",
            "not-a-record\n",
            "W\tminecraft:overworld\tx\t2\t3\tFF00FF00\tBad\n",
            "Y\tminecraft:overworld\t-20\tDeep\n",
        );
        let book = parse(text);
        assert_eq!(book.len("minecraft:overworld"), 1);
        assert!(book.get("minecraft:overworld", "Good").is_some());
        assert_eq!(book.levels("minecraft:overworld"), [("Deep".to_string(), -20)]);
    }

    #[test]
    fn removed_points_take_their_dimension_with_them() {
        let mut book = Book::default();
        assert!(book.insert("d", wp("A", 0)));
        assert!(book.remove("d", "A"));
        assert!(!book.remove("d", "A"));
        assert!(book.is_empty("d"));
    }

    #[test]
    fn saved_levels_replace_by_y_and_cycle() {
        let mut book = Book::default();
        assert!(book.save_level("d", "Cave", -12));
        assert!(book.save_level("d", "Deep", -40));
        assert!(book.save_level("d", "Cave floor", -12), "same Y replaces, no duplicate");
        assert_eq!(book.levels("d").len(), 2);
        let list = book.level_list("d");
        assert_eq!(list.len(), 3);
        assert_eq!(book.next_level("d", None), Some(-12));
        assert_eq!(book.next_level("d", Some(-12)), Some(-40));
        assert_eq!(book.next_level("d", Some(-40)), None, "wraps back to the surface");
        assert!(book.remove_level("d", -12));
        assert_eq!(book.levels("d"), [("Deep".to_string(), -40)]);
    }

    #[test]
    fn saved_levels_are_capped() {
        let mut book = Book::default();
        for y in 0..MAX_LEVELS as i32 {
            assert!(book.save_level("d", &format!("L{y}"), y));
        }
        assert!(!book.save_level("d", "one-too-many", 99));
    }

    #[test]
    fn paths_are_safe_for_any_world_name() {
        let p = path(Path::new("/cfg"), "My World/../x");
        assert!(p.starts_with("/cfg/atlas_map"));
        assert!(!p.file_name().unwrap().to_string_lossy().contains('/'));
    }
}

//! Tested model only: no lifecycle or Detect Size dispatch reaches it on this SDK.
use std::collections::{BTreeMap, BTreeSet};

type Pos = [i32; 3];
type Group = (String, String); // world/dimension identity, structure name

#[derive(Default)]
struct Corners {
    positions: BTreeMap<(String, Pos), String>,
    groups: BTreeMap<Group, BTreeSet<Pos>>,
}

impl Corners {
    fn update(&mut self, world: &str, pos: Pos, corner_name: Option<&str>) {
        let key = (world.to_owned(), pos);
        if let Some(old) = self.positions.remove(&key) {
            let group = (world.to_owned(), old);
            if let Some(positions) = self.groups.get_mut(&group) {
                positions.remove(&pos);
                if positions.is_empty() {
                    self.groups.remove(&group);
                }
            }
        }
        if let Some(name) = corner_name.filter(|name| !name.is_empty()) {
            self.positions.insert(key, name.to_owned());
            self.groups.entry((world.to_owned(), name.to_owned())).or_default().insert(pos);
        }
    }

    fn bounds(&self, world: &str, name: &str, origin: Pos, radius: u32) -> Option<(Pos, Pos)> {
        let mut matching = self.groups.get(&(world.to_owned(), name.to_owned()))?.iter().copied().filter(|p| {
            (0..3).all(|axis| p[axis].abs_diff(origin[axis]) <= radius)
        });
        let first = matching.next()?;
        Some(matching.fold((first, first), |(lo, hi), p| (
            std::array::from_fn(|i| lo[i].min(p[i])),
            std::array::from_fn(|i| hi[i].max(p[i])),
        )))
    }
}

#[test]
fn hundreds_of_corners_are_grouped_and_radius_filtered() {
    let mut cache = Corners::default();
    for x in -400..=400 {
        cache.update("overworld", [x, 64, 0], Some("tower"));
        cache.update("other", [x, 70, 0], Some("tower"));
    }
    assert_eq!(cache.bounds("overworld", "tower", [0, 64, 0], 100), Some(([-100, 64, 0], [100, 64, 0])));
    assert_eq!(cache.bounds("other", "tower", [0, 70, 0], 100), Some(([-100, 70, 0], [100, 70, 0])));
}

#[test]
fn rename_and_removal_do_not_leave_stale_corners() {
    let mut cache = Corners::default();
    let p = [0; 3];
    cache.update("world", p, Some("old"));
    cache.update("world", p, Some("new"));
    assert!(cache.bounds("world", "old", p, 128).is_none());
    assert_eq!(cache.bounds("world", "new", p, 128), Some((p, p)));
    cache.update("world", p, None);
    assert!(cache.groups.is_empty() && cache.positions.is_empty());
}

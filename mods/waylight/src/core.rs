use std::collections::BTreeSet;

pub const COLORS: [u32; 7] = [0x65efe5, 0xa594ff, 0xffa779, 0x86e69c, 0xff83b9, 0xffda77, 0xff333f];
pub const MAX_MARKS: usize = 96;
pub const DEATH_ID: u32 = 97;
pub const ICONS: [(&str, &str); 9] = [
    ("◆", "minecraft:compass"), ("⌂", "minecraft:oak_door"), ("⚑", "minecraft:white_banner"),
    ("✦", "minecraft:diamond"), ("✚", "minecraft:chest"), ("☠", "minecraft:skeleton_skull"), ("✕", "minecraft:barrier"),
    ("▲", "minecraft:iron_pickaxe"), ("◎", "minecraft:ender_eye"),
];
const ENTRIES_ON_SCREEN: usize = 3;
const NEAR: f64 = 72.0;
const FAR: f64 = 8192.0;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mark {
    pub id: u32,
    pub dimension: String,
    pub name: String,
    pub pos: [i32; 3],
    pub color: usize,
    pub visible: bool,
    pub icon: usize,
    pub favorite: bool,
}

impl Mark {
    pub fn anchor(&self) -> [f64; 3] {
        let [x, y, z] = self.pos.map(f64::from);
        [x + 0.5, y, z + 0.5]
    }
}

pub fn clean_name(value: &str) -> String {
    value.chars().filter(|c| !c.is_control() && !matches!(c, '§' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')).take(24).collect::<String>().trim().to_owned()
}

pub fn profile_ok(value: &str) -> bool {
    !value.is_empty() && value.len() <= 32 && value.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

pub fn encode(marks: &[Mark]) -> String {
    let mut out = String::from("WAYLIGHT3\n");
    for m in marks {
        let [x, y, z] = m.pos;
        out.push_str(&format!("{}\t{}\t{x}\t{y}\t{z}\t{}\t{}\t{}\t{}\t{}\n", m.id, m.dimension, m.color, u8::from(m.visible), m.icon, u8::from(m.favorite), m.name));
    }
    out
}

pub fn decode(value: &str) -> Option<Vec<Mark>> {
    let mut lines = value.lines();
    let version = match lines.next()? { "WAYLIGHT1" => 1, "WAYLIGHT2" => 2, "WAYLIGHT3" => 3, _ => return None };
    let mut ids = BTreeSet::new();
    let mut marks = Vec::new();
    for line in lines {
        let mut fields: Vec<_> = line.split('\t').collect();
        if version == 1 && fields.len() == 8 { fields.insert(7, "0"); }
        if version < 3 && fields.len() == 9 { fields.insert(8, "0"); }
        let [id, dim, x, y, z, color, visible, icon, favorite, name]: [&str; 10] = fields.try_into().ok()?;
        let icon: usize = icon.parse().ok()?;
        let id: u32 = id.parse().ok()?;
        let color: usize = color.parse().ok()?;
        let pos = [x.parse::<i32>().ok()?, y.parse::<i32>().ok()?, z.parse::<i32>().ok()?];
        let favorite = match favorite { "0" => false, "1" => true, _ => return None };
        let visible = match visible { "0" => false, "1" => true, _ => return None };
        if marks.len() > MAX_MARKS || id == 0 || id > DEATH_ID || !ids.insert(id) || color >= COLORS.len() || icon >= ICONS.len()
            || dim.is_empty() || dim.len() > 128 || dim.chars().any(char::is_control)
            || name.is_empty() || name != clean_name(name) || pos.iter().any(|p| p.unsigned_abs() > 30_000_000)
        { return None; }
        marks.push(Mark { id, dimension: dim.into(), name: name.into(), pos, color, visible, icon, favorite });
    }
    Some(marks)
}

pub struct Chosen<'a> {
    pub mark: &'a Mark,
    pub distance: f64,
    pub near: bool,
}

pub fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

pub fn choose<'a>(marks: &'a [Mark], dim: &str, camera: [f64; 3], tracking: Option<u32>) -> Vec<Chosen<'a>> {
    let mut result: Vec<_> = marks.iter().filter(|m| m.visible && m.dimension == dim).filter_map(|mark| {
        let distance = distance(mark.anchor(), camera);
        (distance <= FAR).then_some(Chosen { mark, distance, near: distance <= NEAR })
    }).collect();
    result.sort_by(|a, b| (Some(b.mark.id) == tracking).cmp(&(Some(a.mark.id) == tracking)).then_with(|| a.distance.total_cmp(&b.distance)).then_with(|| a.mark.id.cmp(&b.mark.id)));
    result.truncate(ENTRIES_ON_SCREEN);
    result
}

pub fn show_beam(near: bool, enabled: bool, clear: bool) -> bool { near && enabled && clear }

pub fn aim_score(camera: [f64; 3], forward: [f32; 3], mut icon: [f64; 3]) -> f64 {
    icon[1] += 0.5;
    let length = distance(camera, icon);
    if length <= 0.001 { return -1.0; }
    (0..3).map(|i| (icon[i] - camera[i]) / length * f64::from(forward[i])).sum()
}

pub fn icon_anchor(camera: [f64; 3], mut target: [f64; 3]) -> [f64; 3] {
    target[1] += 2.0;
    let scale = 48.0 / distance(camera, target).max(48.0);
    let mut point = std::array::from_fn(|i| camera[i] + (target[i] - camera[i]) * scale);
    point[1] -= 0.5; // the SDK adds this name-tag offset back
    point
}

#[cfg(test)]
mod tests {
    use super::*;
    fn mark(id: u32, x: i32) -> Mark {
        Mark { id, dimension: "overworld".into(), name: "البيت".into(), pos: [x, 64, 0], color: 0, visible: true, icon: 0, favorite: false }
    }
    #[test]
    fn profiles_and_files_are_bounded_and_round_trip() {
        let mut marks = vec![mark(1, 10), mark(2, -20)];
        marks[1].favorite = true;
        assert_eq!(decode("WAYLIGHT2\n1\toverworld\t10\t64\t0\t0\t1\t0\tالبيت\n"), Some(vec![mark(1, 10)]));
        assert_eq!(decode(&encode(&marks)), Some(marks));
        assert!(decode(&encode(&[mark(1, 10), mark(1, 20)])).is_none());
        assert_eq!(decode("WAYLIGHT1\n1\toverworld\t10\t64\t0\t0\t1\tالبيت\n"), Some(vec![mark(1, 10)]));
        assert!(profile_ok("My-world_2") && !profile_ok("../world"));
        assert_eq!(clean_name("\tالبيت\n"), "البيت");
    }
    #[test]
    fn view_caps_markers_filters_dimensions_and_prioritizes_tracking() {
        let mut marks: Vec<_> = (1..=7).map(|id| mark(id, id as i32 * 20)).collect();
        marks[0].visible = false;
        marks[1].dimension = "nether".into();
        let view = choose(&marks, "overworld", [0.0, 64.0, 0.0], Some(7));
        assert_eq!(view.iter().map(|c| (c.mark.id, c.near)).collect::<Vec<_>>(), [(7, false), (3, true), (4, false)]);
        assert!(choose(&marks, "overworld", [f64::NAN, 0.0, 0.0], None).is_empty());
    }
    #[test]
    fn icon_replaces_beam_when_occluded_far_or_disabled() {
        assert!(show_beam(true, true, true));
        for (near, enabled, clear) in [(true, true, false), (false, true, true), (true, false, true)] {
            assert!(!show_beam(near, enabled, clear));
        }
    }
    #[test]
    fn aim_uses_icon_center_and_rejects_targets_behind_camera() {
        let camera = [0.0; 3];
        let icon = [0.0, -0.5, 32.0];
        assert_eq!(aim_score(camera, [0.0, 0.0, 1.0], icon), 1.0);
        assert_eq!(aim_score(camera, [0.0, 0.0, -1.0], icon), -1.0);
    }
    #[test]
    fn far_icon_stays_inside_render_range_in_the_same_direction() {
        let camera = [10.0, 64.0, -10.0];
        let mut icon = icon_anchor(camera, [1010.0, 62.0, -10.0]);
        icon[1] += 0.5;
        assert_eq!(icon, [58.0, 64.0, -10.0]);
    }
}

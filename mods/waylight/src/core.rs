use std::collections::BTreeSet;

pub const COLORS: [u32; 7] = [0x65efe5, 0xa594ff, 0xffa779, 0x86e69c, 0xff83b9, 0xffda77, 0xff333f];
pub const MAX_MARKS: usize = 96;
pub const DEATH_ID: u32 = 97;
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

pub fn valid_name(value: &str) -> Option<String> {
    let clean=clean_name(value);
    (!clean.is_empty() && clean==value.trim()).then_some(clean)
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
        if marks.len() > MAX_MARKS || id == 0 || id > DEATH_ID || !ids.insert(id) || color >= COLORS.len() || icon >= crate::icons::COUNT
            || dim.is_empty() || dim.len() > 128 || dim.chars().any(char::is_control)
            || name.is_empty() || name != clean_name(name) || pos.iter().any(|p| p.unsigned_abs() > 30_000_000)
        { return None; }
        marks.push(Mark { id, dimension: dim.into(), name: name.into(), pos, color, visible, icon, favorite });
    }
    Some(marks)
}

pub fn distance(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

#[derive(Default)]
pub struct Roster {
    pub ids: Vec<u32>,
    pending: Option<(u32, u32, u8)>,
}

impl Roster {
    pub fn update(&mut self, marks: &[Mark], dim: &str, eye: [f64; 3], tracked: Option<u32>, cap: usize, only: bool) {
        let mut distances = [f64::INFINITY; MAX_MARKS+2];
        for m in marks.iter().filter(|m| m.dimension == dim && m.visible && (!only || Some(m.id) == tracked)) {
            let d = distance(m.anchor(), eye);
            if d <= FAR { distances[m.id as usize] = d; }
        }
        let rank = |id: u32| if Some(id) == tracked { -1.0 } else { distances[id as usize] };
        self.ids.retain(|&id| distances[id as usize].is_finite());
        if self.ids.len() > cap { self.ids.sort_by(|&a,&b| rank(a).total_cmp(&rank(b))); self.ids.truncate(cap); }
        let next = |ids: &[u32]| (1..=DEATH_ID).filter(|&id| distances[id as usize].is_finite() && !ids.contains(&id))
            .min_by(|&a,&b| rank(a).total_cmp(&rank(b)).then(a.cmp(&b)));
        while self.ids.len() < cap {
            let Some(id) = next(&self.ids) else { break };
            self.ids.push(id);
        }
        if let (Some(new), Some((slot, &old))) = (next(&self.ids), self.ids.iter().enumerate().max_by(|(_,a),(_,b)| rank(**a).total_cmp(&rank(**b)))) {
            let margin = (rank(old)*0.10).max(4.0);
            if Some(new) == tracked || rank(new)+margin < rank(old) {
                let ticks = self.pending.filter(|&(a,b,_)| a==old && b==new).map_or(1, |(_,_,t)| t+1);
                if ticks >= 4 || Some(new) == tracked { self.ids[slot] = new; self.pending = None; }
                else { self.pending = Some((old,new,ticks)); }
                return;
            }
        }
        self.pending = None;
    }
}

#[derive(Default)]
pub struct Fade { prev: f32, value: f32 }
impl Fade {
    pub fn update(&mut self, on: bool, reduce: bool) {
        let target = if on { 1.0 } else { 0.0 };
        self.prev = self.value;
        self.value = if reduce { target } else { (self.value + if on { 1.0/6.0 } else { -1.0/6.0 }).clamp(0.0, 1.0) };
        if reduce || (self.value-target).abs() < 0.001 { self.value = target; }
        if reduce { self.prev = self.value; }
    }
    pub fn sample(&self, fraction: f32) -> f32 { self.prev + (self.value-self.prev)*fraction.clamp(0.0,1.0) }
    pub fn gone(&self) -> bool { self.prev == 0.0 && self.value == 0.0 }
}

pub fn show_beam(d: f64, enabled: bool, clear: bool) -> bool { d <= NEAR && enabled && clear }

pub fn aim_threshold(d: f64) -> f64 {
    (3.0 - (d-20.0).max(0.0)*0.0375).clamp(1.0, 3.0).to_radians().cos()
}

pub fn display_distance(d: f64) -> (bool, String) {
    if d >= 1000.0 { (true, format!("{:.1}",d/1000.0)) }
    else { (false, format!("{:.0}",d.clamp(0.0,999.0))) }
}

pub fn smoothstep(t: f32) -> f32 { let t=t.clamp(0.0,1.0); t*t*(3.0-2.0*t) }

pub fn beam_strength(distance: f64, horizontal: f64, forward_y: f32) -> f32 {
    let base = smoothstep(((distance-4.0)/8.0) as f32);
    let vertical = smoothstep((forward_y-0.94)/0.038) * (1.0-smoothstep((horizontal/10.0) as f32));
    base*(1.0-vertical)
}

pub fn edge_point(dir: [f32;2], size: [f32;2]) -> Option<[f32;2]> {
    if !dir.iter().all(|v| v.is_finite()) || size[0] < 100.0 || size[1] < 80.0 { return None; }
    let [x,y] = if dir[0].abs()+dir[1].abs() < 0.0001 { [0.0,1.0] } else { dir };
    let t = ((size[0]*0.5-34.0)/x.abs()).min(((size[1]*0.5-28.0)/y.abs()));
    Some([size[0]*0.5+x*t,size[1]*0.5+y*t])
}

pub fn scroll_step(current: f32, target: f32, max: f32, dt: f32) -> f32 {
    let target = target.clamp(0.0,max);
    if (current-target).abs() < 0.01 { target }
    else { (current+(target-current)*(1.0-(-14.0*dt.clamp(0.0,0.1)).exp())).clamp(0.0,max) }
}

pub fn is_drag(start: [f32;2], end: [f32;2]) -> bool {
    (start[0]-end[0]).hypot(start[1]-end[1]) >= 5.0
}

pub fn drag_target(offset: f32, delta_rows: f32, max: usize) -> f32 {
    (offset+delta_rows).clamp(0.0,max as f32)
}

pub fn confirm_delete(pending: Option<(u32, f32)>, selected: u32) -> bool {
    pending.is_some_and(|(id,seconds)| id==selected && (0.0..3.0).contains(&seconds))
}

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
        assert_eq!(valid_name(" البيت "),Some("البيت".into()));
        assert_eq!(valid_name("   "),None);
        assert_eq!(valid_name("a§b"),None);
    }
    #[test]
    fn roster_holds_close_rivals_then_replaces_after_grace() {
        let mut r = Roster::default();
        let mut marks = [mark(1, 30),mark(2,32)];
        let eye = [0.0,64.0,0.0];
        r.update(&marks,"overworld",eye,None,1,false);
        assert_eq!(r.ids,[1]);
        marks[1].pos[0] = 28;
        r.update(&marks,"overworld",eye,None,1,false);
        assert_eq!(r.ids,[1]);
        marks[1].pos[0] = 18;
        for _ in 0..3 { r.update(&marks,"overworld",eye,None,1,false); assert_eq!(r.ids,[1]); }
        r.update(&marks,"overworld",eye,None,1,false);
        assert_eq!(r.ids,[2]);
        r.update(&marks,"overworld",eye,Some(1),1,false);
        assert_eq!(r.ids,[1]);
        marks[0].visible = false;
        r.update(&marks,"overworld",eye,Some(1),1,true);
        assert!(r.ids.is_empty());
    }
    #[test]
    fn fade_and_beam_limits() {
        let mut f = Fade::default();
        f.update(true,false);
        assert!((f.sample(0.5)-1.0/12.0).abs()<0.001);
        for _ in 0..5 { f.update(true,false); }
        assert_eq!(f.sample(1.0),1.0);
        for _ in 0..7 { f.update(false,false); }
        assert!(f.gone());
        f.update(true,true);
        assert_eq!(f.sample(0.0),1.0);
        assert!(show_beam(20.0,true,true));
        assert!(!show_beam(20.0,true,false));
        assert_eq!(beam_strength(1.0,1.0,1.0),0.0);
        assert_eq!(beam_strength(12.0,0.0,1.0),0.0);
        assert_eq!(beam_strength(12.0,12.0,0.0),1.0);
    }
    #[test]
    fn touch_cone_distance_scroll_and_edge() {
        for (d,deg) in [(20.0,3.0),(60.0,1.5),(300.0,1.0)] {
            assert!((aim_threshold(d).acos().to_degrees()-deg).abs()<0.0001);
        }
        assert_eq!(display_distance(999.9),(false,"999".into()));
        assert_eq!(display_distance(1230.0),(true,"1.2".into()));
        assert_eq!(edge_point([2.0,0.0],[360.0,180.0]),Some([326.0,90.0]));
        assert_eq!(edge_point([0.0,0.0],[360.0,180.0]),Some([180.0,152.0]));
        let s=scroll_step(0.0,3.0,5.0,0.016);
        assert!(s>0.0 && s<3.0);
        assert_eq!(scroll_step(4.0,9.0,1.0,0.1),1.0);
        assert!(!is_drag([0.0;2],[3.0,3.0]));
        assert!(is_drag([0.0;2],[3.0,4.0]));
        assert_eq!(drag_target(1.0,3.8,4),4.0);
        assert_eq!(drag_target(1.0,-3.8,4),0.0);
        assert!(confirm_delete(Some((1,2.99)),1));
        assert!(!confirm_delete(Some((1,3.0)),1));
        assert!(!confirm_delete(Some((2,0.1)),1));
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

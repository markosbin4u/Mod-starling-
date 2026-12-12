//! Host-free Easy Place math, wire contract, pacing and per-player state (v0.3.3+).
//!
//! Mirrors Litematica's `easyPlaceMode` contract inside Starling's fair-play boundary:
//! - default **ON** per player since v0.3.6 (`enabled_override: None` follows `easy_place_default`,
//!   itself ON; `/schem easy off` opts out for the session and mod policy still wins);
//! - closest missing wanted cell along the look ray first (`easyPlaceFirst = true`), including ghost
//!   cells in air before the clicked world block, capped to `EASY_MAX_TRACE` (6 blocks) on the client;
//! - the client sends only a tiny closed [`EasyPlaceRequest`] over an optional typed channel and cancels
//!   its own click **only** after the send is accepted, so no wrong held item is ever placed or predicted;
//! - the server re-checks identity (`load_id`), visible layer, dimension, reach + `block_interaction_range`,
//!   look direction ([`aim_consistent`]), `Missing` status, support, survival/obstruction, pristine carried
//!   items and mod vetoes, then runs `auto_place`'s single `commit_one` transaction for the **exact**
//!   schematic `BlockState` (all facings / halves / axes / multi-part companions, no Carpet protocol).

use crate::auto_core::{PlacePause, block_aabb_dist2, face_from_offset};

/// Minimum server ticks between two Easy Place requests from one player (≤ 10 explicit clicks/s;
/// held use is additionally paced by vanilla's 4-tick `rightClickDelay` on the client).
pub const EASY_PLACE_MIN_INTERVAL: u64 = 2;
/// Minimum ticks before an unchanged refusal reason repeats on the action bar.
pub const EASY_NOTICE_INTERVAL: u64 = 40;
/// Litematica's client ghost-ray cap (6 blocks); effective trace is `min(6.0, reach + 0.5)`.
pub const EASY_MAX_TRACE: f64 = 6.0;
/// Hard cap on voxel steps per click (a 6-block ray crosses at most ~19 grid planes + start cell).
pub const EASY_MAX_STEPS: usize = 24;
/// Server expanded-AABB half-padding (blocks) absorbing 1–2 ticks of touch look / move latency.
pub const EASY_AIM_PAD: f64 = 0.45;
/// Additional ray-entry distance slack beyond `reach + EASY_AIM_PAD`.
pub const EASY_AIM_DIST_SLACK: f64 = 0.9;
/// Vanilla `BlockPos` horizontal bound (`SharedConstants.MAX_BLOCK_COORDINATE` / world border).
pub const MAX_BLOCK_XZ: i32 = 30_000_000;
/// Generous vertical sanity bound; the live level / world border applies the real height limit.
pub const MAX_BLOCK_Y: i32 = 30_000_000;

const ORIGIN_EPS: f64 = 1.0e-7;
const TIE_EPS: f64 = 1.0e-9;
const STOP_EPS: f64 = 1.0e-3;

/// Closed client → server Easy Place click (no item id, count, state or command crosses the wire).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct EasyPlaceRequest {
    /// Wanted schematic cell the client aimed at.
    pub pos: [i32; 3],
    /// Outward unit normal of the support face clicked (`[0, 1, 0]` = clicked top of block below).
    pub face: [i32; 3],
    /// Server-assigned `Session::load_id` from `HoloSync` (`0` is never valid).
    pub load_id: u32,
}

impl EasyPlaceRequest {
    pub fn valid(&self) -> bool {
        self.load_id != 0 && valid_block_pos(self.pos) && valid_face(self.face)
    }
}

/// One wanted cell hit by the client look ray.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EasyAim {
    pub pos: [i32; 3],
    /// Outward normal of the face entered (`[0; 3]` when the eye started inside the cell).
    pub face: [i32; 3],
    pub dist: f64,
}

/// Per-player Easy Place session state. Never persisted; follows Settings (ON by default).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct EasyState {
    /// `None` follows Settings (`easy_place_default`, ON); `/schem easy on|off|default` overrides.
    pub enabled_override: Option<bool>,
    /// `None` follows Settings (`easy_place_hold`, ON); `/schem easy hold [on|off|toggle|default]`.
    pub hold_override: Option<bool>,
    pub placed_total: u32,
    pub last_req_tick: Option<u64>,
    pub notice: Option<(PlacePause, Option<String>)>,
    pub notice_tick: u64,
}

impl EasyState {
    pub fn effective(&self, allow: bool, default_on: bool) -> bool {
        allow && self.enabled_override.unwrap_or(default_on)
    }

    pub fn hold(&self, default_hold: bool) -> bool {
        self.hold_override.unwrap_or(default_hold)
    }

    pub fn record_placed(&mut self, count: usize) {
        let n = u32::try_from(count).unwrap_or(u32::MAX);
        self.placed_total = self.placed_total.saturating_add(n);
        self.notice = None;
    }

    /// True when this refusal should be shown on the action bar now (new reason/item, or ≥ 40 t).
    pub fn notice_due(
        &mut self,
        pause: PlacePause,
        item: Option<String>,
        now: u64,
    ) -> bool {
        let key = (pause, item);
        let changed = self.notice.as_ref() != Some(&key);
        if changed || now.saturating_sub(self.notice_tick) >= EASY_NOTICE_INTERVAL {
            self.notice = Some(key);
            self.notice_tick = now;
            return true;
        }
        false
    }
}

pub fn valid_block_pos(pos: [i32; 3]) -> bool {
    (-MAX_BLOCK_XZ..=MAX_BLOCK_XZ).contains(&pos[0])
        && (-MAX_BLOCK_Y..=MAX_BLOCK_Y).contains(&pos[1])
        && (-MAX_BLOCK_XZ..=MAX_BLOCK_XZ).contains(&pos[2])
}

/// Exactly one axis is `+1` or `-1` and the other two are `0`.
pub fn valid_face(face: [i32; 3]) -> bool {
    face.iter().map(|&v| i64::from(v).abs()).sum::<i64>() == 1
}

pub fn step_pos(pos: [i32; 3], delta: [i32; 3]) -> Option<[i32; 3]> {
    let out = [
        pos[0].checked_add(delta[0])?,
        pos[1].checked_add(delta[1])?,
        pos[2].checked_add(delta[2])?,
    ];
    valid_block_pos(out).then_some(out)
}

/// Resolve `(support, clicked_face_offset)` only when `support + face == target` and `offset` maps to
/// a real `BlockFace` (`auto_core::face_from_offset` takes target → support, hence `-face`).
pub fn support_face_for(target: [i32; 3], face: [i32; 3]) -> Option<([i32; 3], mod_api::BlockFace)> {
    if !valid_block_pos(target) || !valid_face(face) {
        return None;
    }
    let offset = face.map(|v| -v);
    let support = step_pos(target, offset)?;
    let bf = face_from_offset(offset)?;
    Some((support, bf))
}

/// When `target` has nothing to lean on, put the click on a neighbour that does.
///
/// Vanilla refuses a placement whose support face is adjacent to nothing, and so did this mod —
/// there was no way at all to set a block in mid-air, which a build with an overhang or a lamp on
/// a chain needs. This finds a face of `target` whose opposite neighbour is a solid block and
/// returns that neighbour and the face of it to click, so the game places the block into `target`
/// through a legal face.
///
/// The order matters: down first, because a floor is what a builder means when they aim at air
/// under a wall; then the four sides; up last. `solid` is asked about a block and answers whether
/// it gives a placement face — a caller passes its own world lookup.
pub fn floating_anchor(
    target: [i32; 3],
    solid: impl Fn([i32; 3]) -> bool,
) -> Option<([i32; 3], [i32; 3])> {
    if !valid_block_pos(target) {
        return None;
    }
    // Down first: a floor is what a builder means when they aim at air under a wall. Then the
    // four sides, and a ceiling last, which is the least useful way to prop a block up.
    const ORDER: [[i32; 3]; 6] = [
        [0, -1, 0],
        [1, 0, 0],
        [-1, 0, 0],
        [0, 0, 1],
        [0, 0, -1],
        [0, 1, 0],
    ];
    for step in ORDER {
        let neighbour = step_pos(target, step)?;
        if !solid(neighbour) {
            continue;
        }
        // The offset back towards the target is the direction the click travels, which is the
        // shape `EasyPlaceRequest::face` holds.
        return Some((neighbour, step.map(|v| -v)));
    }
    None
}

/// Vanilla `Entity.calculateViewVector`: `yaw = 0` looks `+Z`, `yaw = 90` looks `-X`, negative
/// `pitch` looks up (`pitch = -90` → `+Y`).
pub fn look_direction(yaw_deg: f32, pitch_deg: f32) -> Option<[f64; 3]> {
    if !yaw_deg.is_finite() || !pitch_deg.is_finite() {
        return None;
    }
    let yaw = (f64::from(yaw_deg) * std::f64::consts::PI / 180.0).rem_euclid(std::f64::consts::TAU);
    let pitch = f64::from(pitch_deg.clamp(-90.0, 90.0)) * std::f64::consts::PI / 180.0;
    let cp = pitch.cos();
    let v = [-yaw.sin() * cp, -pitch.sin(), yaw.cos() * cp];
    unit_vector(v)
}

pub(crate) fn unit_vector(v: [f64; 3]) -> Option<[f64; 3]> {
    if !v.iter().all(|c| c.is_finite()) {
        return None;
    }
    let len = v.iter().map(|c| c * c).sum::<f64>().sqrt();
    if !len.is_finite() || len <= 1.0e-9 {
        return None;
    }
    Some(v.map(|c| c / len))
}

/// First ray parameter `t >= 0` entering `[lo, hi]` (slab test); `Some(0.0)` if already inside.
pub(crate) fn ray_box_enter(eye: [f64; 3], dir: [f64; 3], lo: [f64; 3], hi: [f64; 3]) -> Option<f64> {
    let mut tmin = 0.0_f64;
    let mut tmax = f64::INFINITY;
    for a in 0..3 {
        if !eye[a].is_finite() || !dir[a].is_finite() || !lo[a].is_finite() || !hi[a].is_finite() {
            return None;
        }
        if dir[a].abs() <= 1.0e-12 {
            if eye[a] < lo[a] || eye[a] > hi[a] {
                return None;
            }
            continue;
        }
        let inv = 1.0 / dir[a];
        let mut t0 = (lo[a] - eye[a]) * inv;
        let mut t1 = (hi[a] - eye[a]) * inv;
        if t0 > t1 {
            std::mem::swap(&mut t0, &mut t1);
        }
        tmin = tmin.max(t0);
        tmax = tmax.min(t1);
        if tmin > tmax {
            return None;
        }
    }
    tmin.is_finite().then_some(tmin)
}

/// Server anti-abuse aim gate: target AABB must be within `reach + 0.25` of the authoritative eye,
/// and when the server's live `Entity.getViewVector` is readable the ray must meet the target AABB
/// expanded by `EASY_AIM_PAD` within `reach + EASY_AIM_PAD + EASY_AIM_DIST_SLACK`. An unreadable view
/// vector falls back to the distance gate alone rather than locking out a valid click.
pub fn aim_consistent(
    eye: [f64; 3],
    view: Option<[f64; 3]>,
    pos: [i32; 3],
    reach: f64,
) -> bool {
    if !valid_block_pos(pos)
        || !reach.is_finite()
        || reach <= 0.0
        || !eye.iter().all(|c| c.is_finite())
    {
        return false;
    }
    let dist_cap = reach + 0.25;
    if block_aabb_dist2(eye, pos) > dist_cap * dist_cap {
        return false;
    }
    let Some(dir) = view.and_then(unit_vector) else {
        return true;
    };
    let lo = pos.map(|c| f64::from(c) - EASY_AIM_PAD);
    let hi = pos.map(|c| f64::from(c) + 1.0 + EASY_AIM_PAD);
    ray_box_enter(eye, dir, lo, hi).is_some_and(|t| t <= reach + EASY_AIM_PAD + EASY_AIM_DIST_SLACK)
}

/// Bounded Amanatides–Woo voxel walk from `eye` along `dir`, closest first (`easyPlaceFirst = true`).
///
/// `stop_dist` is the distance to the vanilla crosshair block, if any: voxels entered up to
/// `stop_dist + 1e-3` are visited (so a replaceable clicked block such as grass / snow / water is
/// included, while blocks behind a solid wall are never reached). `probe(pos, entry_face, t)`
/// returns `true` to accept that cell; the first accepted cell wins. `[0; 3]` entry face means the
/// eye started inside `pos`.
pub fn trace_ray(
    eye: [f64; 3],
    dir: [f64; 3],
    max_dist: f64,
    stop_dist: Option<f64>,
    mut probe: impl FnMut([i32; 3], [i32; 3], f64) -> bool,
) -> Option<EasyAim> {
    if !max_dist.is_finite()
        || max_dist <= 0.0
        || !eye.iter().all(|c| c.is_finite())
        || stop_dist.is_some_and(|d| !d.is_finite() || d < 0.0)
    {
        return None;
    }
    let dir = unit_vector(dir)?;
    let limit = stop_dist.map_or(max_dist, |d| (d + STOP_EPS).min(max_dist));
    // Nudge along the ray so an eye exactly on a grid plane starts strictly inside the forward cell.
    let start = [
        eye[0] + dir[0] * ORIGIN_EPS,
        eye[1] + dir[1] * ORIGIN_EPS,
        eye[2] + dir[2] * ORIGIN_EPS,
    ];
    if start.iter().any(|&c| c < f64::from(i32::MIN) + 2.0 || c > f64::from(i32::MAX) - 2.0) {
        return None;
    }
    let mut cell = [0i32; 3];
    let mut step = [0i32; 3];
    let mut t_max = [f64::INFINITY; 3];
    let mut t_delta = [f64::INFINITY; 3];
    for a in 0..3 {
        let f = start[a].floor();
        if f < f64::from(i32::MIN) || f > f64::from(i32::MAX) {
            return None;
        }
        #[allow(clippy::cast_possible_truncation)]
        {
            cell[a] = f as i32;
        }
        if dir[a] > 1.0e-12 {
            step[a] = 1;
            t_max[a] = (f + 1.0 - start[a]) / dir[a];
            t_delta[a] = 1.0 / dir[a];
        } else if dir[a] < -1.0e-12 {
            step[a] = -1;
            t_max[a] = (start[a] - f) / -dir[a];
            t_delta[a] = 1.0 / -dir[a];
        }
    }
    if !valid_block_pos(cell) {
        return None;
    }
    if probe(cell, [0; 3], 0.0) {
        return Some(EasyAim {
            pos: cell,
            face: [0; 3],
            dist: 0.0,
        });
    }

    for _ in 0..EASY_MAX_STEPS {
        let t_next = t_max[0].min(t_max[1]).min(t_max[2]);
        if !t_next.is_finite() || t_next > limit {
            return None;
        }
        let mut next = cell;
        let mut face_axis: Option<usize> = None;
        for a in 0..3 {
            if step[a] != 0 && t_max[a] <= t_next + TIE_EPS {
                next[a] = next[a].checked_add(step[a])?;
                t_max[a] += t_delta[a];
                if face_axis.is_none_or(|b| dir[a].abs() > dir[b].abs() + 1.0e-12) {
                    face_axis = Some(a);
                }
            }
        }
        if !valid_block_pos(next) {
            return None;
        }
        let axis = face_axis?;
        let mut face = [0i32; 3];
        face[axis] = -step[axis];
        let dist = (t_next - ORIGIN_EPS).max(0.0);
        if probe(next, face, dist) {
            return Some(EasyAim {
                pos: next,
                face,
                dist,
            });
        }
        cell = next;
    }
    None
}

/// Per-player request pacing (`EASY_PLACE_MIN_INTERVAL`), independent of panel keybind pacing.
pub fn request_allowed(last: &mut Option<u64>, now: u64) -> bool {
    if last.is_some_and(|prev| now.saturating_sub(prev) < EASY_PLACE_MIN_INTERVAL) {
        return false;
    }
    *last = Some(now);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use mod_api::BlockFace;

    fn close(a: [f64; 3], b: [f64; 3]) {
        for i in 0..3 {
            assert!((a[i] - b[i]).abs() < 1.0e-6, "{a:?} vs {b:?} at {i}");
        }
    }

    #[test]
    fn look_vectors_match_vanilla_axes_and_reject_non_finite() {
        close(look_direction(0.0, 0.0).unwrap(), [0.0, 0.0, 1.0]);
        close(look_direction(90.0, 0.0).unwrap(), [-1.0, 0.0, 0.0]);
        close(look_direction(-90.0, 0.0).unwrap(), [1.0, 0.0, 0.0]);
        close(look_direction(180.0, 0.0).unwrap(), [0.0, 0.0, -1.0]);
        close(look_direction(0.0, -90.0).unwrap(), [0.0, 1.0, 0.0]);
        close(look_direction(0.0, 90.0).unwrap(), [0.0, -1.0, 0.0]);
        assert_eq!(look_direction(f32::NAN, 0.0), None);
        assert_eq!(look_direction(0.0, f32::INFINITY), None);
    }

    #[test]
    fn dda_picks_closest_missing_ghost_in_air_first() {
        let mut visited = Vec::new();
        let hit = trace_ray([0.5, 1.5, 0.5], [0.0, 0.0, 1.0], 5.0, Some(4.2), |pos, _, _| {
            visited.push(pos);
            pos[2] == 2 || pos[2] == 4
        })
        .unwrap();
        assert_eq!(hit.pos, [0, 1, 2]);
        assert_eq!(hit.face, [0, 0, -1]);
        assert!((hit.dist - 1.5).abs() < 1.0e-6);
        assert!(!visited.contains(&[0, 1, 4]), "closest-first stops at z=2");
        assert!(!visited.contains(&[0, 1, 5]), "never probes behind the wall");
    }

    #[test]
    fn dda_reaches_support_face_cell_and_replaceable_hit() {
        // Looking down at floor block [0, 1, 0] top y=2.0 visits [0, 2, 0] first (normal right-click).
        let eye = [0.5, 3.6, 0.5];
        let stop = 1.6; // hits y = 2.0 plane
        let on_top = trace_ray(eye, [0.0, -1.0, 0.0], 4.5, Some(stop), |pos, _, _| {
            pos == [0, 2, 0]
        })
        .unwrap();
        assert_eq!(on_top.pos, [0, 2, 0]);
        // Entering downward from [0, 3, 0] gives outward normal +Y: target - [0, 1, 0] = floor [0, 1, 0].
        assert_eq!(on_top.face, [0, 1, 0]);
        assert_eq!(
            support_face_for(on_top.pos, on_top.face),
            Some(([0, 1, 0], BlockFace::Up))
        );

        // Replaceable clicked block inside the hit voxel (grass at [0, 2, 0]) is reached at stop + eps.
        let grass = trace_ray(eye, [0.0, -1.0, 0.0], 4.5, Some(1.2), |pos, _, _| {
            pos == [0, 2, 0]
        })
        .unwrap();
        assert_eq!(grass.pos, [0, 2, 0]);

        // Eye starting inside a replaceable cell (water / tall grass) can target it at t = 0.
        let inside = trace_ray([0.5, 2.5, 0.5], [0.0, 0.0, 1.0], 4.5, None, |pos, face, _| {
            pos == [0, 2, 0] && face == [0; 3]
        })
        .unwrap();
        assert_eq!(inside.dist, 0.0);
    }

    #[test]
    fn dda_handles_negative_coords_boundaries_diagonals_and_caps() {
        let neg = trace_ray([-0.5, 1.5, -0.5], [0.0, 0.0, -1.0], 4.5, None, |pos, _, _| {
            pos == [-1, 1, -3]
        })
        .unwrap();
        assert_eq!(neg.pos, [-1, 1, -3]);
        assert_eq!(neg.face, [0, 0, 1]);

        // Exact integer boundary + diagonal: nudged start stays in the forward cell, never overflows.
        let diag = trace_ray([0.0, 1.5, 0.0], [1.0, 0.0, 1.0], 6.0, None, |pos, _, _| {
            pos == [1, 1, 1]
        });
        assert_eq!(diag.unwrap().pos, [1, 1, 1]);

        assert_eq!(
            trace_ray([0.5; 3], [0.0; 3], 4.5, None, |_, _, _| true),
            None,
            "zero direction never probes"
        );
        assert_eq!(
            trace_ray([f64::NAN, 0.0, 0.0], [1.0, 0.0, 0.0], 4.5, None, |_, _, _| true),
            None
        );
        assert_eq!(
            trace_ray([0.5; 3], [1.0, 0.0, 0.0], 1.2, Some(0.5), |pos, _, _| {
                pos == [3, 0, 0]
            }),
            None,
            "world stop caps the walk"
        );
        assert_eq!(
            trace_ray([MAX_BLOCK_XZ as f64 - 0.5, 0.5, 0.5], [1.0, 0.0, 0.0], 6.0, None, |_, _, _| false),
            None,
            "leaving valid coordinates stops cleanly"
        );
    }

    #[test]
    fn server_aim_gate_accepts_touch_jitter_and_rejects_off_axis_or_behind() {
        let eye = [0.5, 1.62, 0.5];
        let fwd = look_direction(0.0, 0.0);
        // Aimed block 3 blocks ahead: straight on and with ~0.35-block crosshair drift both pass.
        assert!(aim_consistent(eye, fwd, [0, 1, 4], 4.5));
        let drifted = unit_vector([0.35, -0.1, 3.9]);
        assert!(aim_consistent(eye, drifted, [0, 1, 4], 4.5));
        // Behind the player, ~90 deg off axis, beyond reach, or invalid inputs are refused.
        assert!(!aim_consistent(eye, fwd, [0, 1, -3], 4.5));
        assert!(!aim_consistent(eye, fwd, [4, 1, 0], 4.5));
        assert!(!aim_consistent(eye, fwd, [0, 1, 8], 4.5));
        assert!(!aim_consistent(eye, fwd, [0, 1, 4], f64::NAN));
        // Unavailable server view vector falls back to the reach gate only.
        assert!(aim_consistent(eye, None, [0, 1, 4], 4.5));
        assert!(!aim_consistent(eye, None, [0, 1, 8], 4.5));
    }

    #[test]
    fn wire_request_and_face_validation_are_strict() {
        for face in [[0, 1, 0], [0, -1, 0], [1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1]] {
            let req = EasyPlaceRequest { pos: [10, 64, -5], face, load_id: 3 };
            assert!(req.valid());
            let (support, bf) = support_face_for(req.pos, face).unwrap();
            assert_eq!(step_pos(support, face), Some(req.pos));
            let expected = match face {
                [0, 1, 0] => BlockFace::Up,
                [0, -1, 0] => BlockFace::Down,
                [0, 0, -1] => BlockFace::North,
                [0, 0, 1] => BlockFace::South,
                [-1, 0, 0] => BlockFace::West,
                _ => BlockFace::East,
            };
            assert_eq!(bf, expected);
        }
        for bad in [
            EasyPlaceRequest { pos: [0, 64, 0], face: [0, 1, 0], load_id: 0 },
            EasyPlaceRequest { pos: [0, 64, 0], face: [0, 0, 0], load_id: 1 },
            EasyPlaceRequest { pos: [0, 64, 0], face: [1, 1, 0], load_id: 1 },
            EasyPlaceRequest { pos: [0, 64, 0], face: [2, 0, 0], load_id: 1 },
            EasyPlaceRequest { pos: [MAX_BLOCK_XZ + 1, 64, 0], face: [0, 1, 0], load_id: 1 },
        ] {
            assert!(!bad.valid(), "{bad:?}");
            if bad.load_id != 0 {
                // `valid()` owns the `load_id` gate; `support_face_for` validates pos + face.
                assert!(support_face_for(bad.pos, bad.face).is_none(), "{bad:?}");
            }
        }
        assert!(step_pos([i32::MAX, 0, 0], [1, 0, 0]).is_none());
        assert!(!valid_block_pos([i32::MIN, 0, 0]));
        assert!(!valid_block_pos([0, i32::MIN, 0]));
        assert!(valid_block_pos([-MAX_BLOCK_XZ, -MAX_BLOCK_Y, MAX_BLOCK_XZ]));
    }

    #[test]
    fn easy_state_defaults_pacing_and_notice_throttle() {
        let mut st = EasyState::default();
        assert!(!st.effective(true, false), "explicit OFF setting is respected");
        assert!(st.effective(true, true), "v0.3.6 default: ON");
        assert!(!st.effective(false, true), "policy gate wins over default");
        st.enabled_override = Some(true);
        assert!(st.effective(true, false));
        assert!(!st.effective(false, false));
        st.enabled_override = Some(false);
        assert!(!st.effective(true, true), "per-session /schem easy off wins over default ON");
        assert!(st.hold(true));
        st.hold_override = Some(false);
        assert!(!st.hold(true));
        st.hold_override = Some(true);
        assert!(st.hold(false));

        let mut last = None;
        assert!(request_allowed(&mut last, 100));
        assert!(!request_allowed(&mut last, 101));
        assert!(request_allowed(&mut last, 102));

        assert!(st.notice_due(PlacePause::MissingItem, Some("minecraft:stone".into()), 200));
        assert!(!st.notice_due(PlacePause::MissingItem, Some("minecraft:stone".into()), 220));
        assert!(st.notice_due(PlacePause::MissingItem, Some("minecraft:stone".into()), 240));
        assert!(st.notice_due(PlacePause::MissingItem, Some("minecraft:dirt".into()), 241));
        st.record_placed(2);
        assert_eq!(st.placed_total, 2);
        assert!(st.notice.is_none());

    #[test]
    fn a_floating_block_leans_on_the_floor_below_it() {
        let floor = [5, 63, 5];
        let found = floating_anchor([5, 64, 5], |p| p == floor).expect("a floor below");
        assert_eq!(found.0, floor, "the floor block is the anchor");
        assert_eq!(found.1, [0, 1, 0], "the click travels up into the gap");
    }

    #[test]
    fn a_wall_beside_the_gap_is_the_next_choice() {
        // Nothing below, a wall to the east: the anchor is that wall.
        let wall = [6, 64, 5];
        let found = floating_anchor([5, 64, 5], |p| p == wall).expect("a wall beside");
        assert_eq!(found.0, wall);
        assert_eq!(found.1, [-1, 0, 0], "the click travels west into the gap");
    }

    #[test]
    fn a_ceiling_is_a_last_resort() {
        let ceiling = [5, 65, 5];
        let found = floating_anchor([5, 64, 5], |p| p == ceiling).expect("a ceiling above");
        assert_eq!(found.1, [0, -1, 0], "the click travels down into the gap");
    }

    #[test]
    fn a_block_with_no_neighbour_at_all_has_no_anchor() {
        assert!(floating_anchor([5, 64, 5], |_| false).is_none());
    }

    #[test]
    fn the_floor_wins_over_a_wall_when_both_are_there() {
        let floor = [5, 63, 5];
        let wall = [6, 64, 5];
        let found = floating_anchor([5, 64, 5], |p| p == floor || p == wall).unwrap();
        assert_eq!(found.0, floor, "a floor is what a builder means by support");
    }

    }
}

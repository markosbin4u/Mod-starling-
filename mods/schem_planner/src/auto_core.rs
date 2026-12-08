//! Host-free policy for the opt-in Survival-fair auto-placer and ground alignment.
//!
//! Every rule that decides *whether* a placement is honest (reach on the block AABB, world-border
//! bounds, hotbar/offhand/main-slot plain-stack consumption, multi-unit slab/layer costs, pause
//! reasons and rate limits) lives here with no `Host`, world or file access so it is exhaustively
//! unit-testable. Only `auto_place.rs` turns an accepted plan into a journalled host transaction.

use mod_api::{BlockFace, BlockState as GameState, ItemKey};
use schem_core::plan::MappedState;

/// Default ticks between automatic placement runs (10 blocks/s at burst 1 on a 20 TPS server).
pub const DEFAULT_AUTO_INTERVAL: u32 = 2;
pub const MIN_AUTO_INTERVAL: u32 = 1;
pub const MAX_AUTO_INTERVAL: u32 = 20;
/// Default blocks committed in one server tick for one player.
pub const DEFAULT_AUTO_BURST: u32 = 1;
pub const MIN_AUTO_BURST: u32 = 1;
pub const MAX_AUTO_BURST: u32 = 4;
/// Reach slider unit: tenths of a block (`45` = 4.5 blocks, vanilla Survival reach).
pub const DEFAULT_REACH_TENTHS: u32 = 45;
pub const MIN_REACH_TENTHS: u32 = 20;
/// Vanilla's unmodified maximum block interaction range (5.0 in Creative, 4.5 in Survival).
pub const MAX_REACH_TENTHS: u32 = 50;
/// Non-empty layers considered around the player in one pass.
pub const MAX_AUTO_LAYERS: usize = 4;
/// Rotating per-tick cap on matching schematic cells inspected before world probes.
pub const MAX_AUTO_CANDIDATES: usize = 128;
/// Per-tick cap on live world / inventory candidate probes.
pub const MAX_AUTO_PROBES: usize = 24;
/// Minimum server ticks between two keybind / control-packet actions from one player.
pub const CONTROL_MIN_INTERVAL: u64 = 2;
/// Minimum ticks between two *different* pause chat notices without progress (anti-flap). An
/// unchanged pause never repeats in chat: the sidebar / action bar carries its live state instead.
pub const PAUSE_FLAP_MIN_INTERVAL: u64 = 20;
/// Full block mined (`destroy_progress` sums to `1.0`), tracked in integer millionths so `AutoState`
/// stays `Eq` and accumulates without float drift.
pub const MINE_DONE_MICRO: u64 = 1_000_000;
/// Hard cap on continuous mining of one wrong block (30 s at 20 TPS: covers vanilla diamond-pick
/// obsidian ~9.4 s and wooden-pick ender chest ~16.9 s, while never AFK-grinding near-unbreakables).
pub const MAX_MINE_TICKS: u32 = 600;
/// Arm-swing cadence while mining (vanilla swings roughly every 4 ticks).
pub const MINE_SWING_INTERVAL: u32 = 4;
/// Vanilla Creative `MultiPlayerGameMode.destroyDelay` between block breaks.
pub const CREATIVE_BREAK_INTERVAL: u64 = 5;

/// Cached item cost of one `(region, palette_index)` entry, mirroring `Session::targets`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PlaceCost {
    pub item: Option<ItemKey>,
    pub item_id: Option<String>,
    pub units: u32,
    pub fluid: bool,
    pub companion_only: bool,
    pub unresolved: bool,
}

impl PlaceCost {
    pub fn from_mapped(mapped: &MappedState, item: Option<ItemKey>) -> Self {
        match mapped {
            MappedState::Skip => Self {
                companion_only: true,
                ..Self::default()
            },
            MappedState::Item { id, per, fluid } => Self {
                item,
                item_id: Some(id.clone()),
                units: u32::try_from(*per).unwrap_or(u32::MAX),
                fluid: *fluid,
                companion_only: *per == 0,
                unresolved: item.is_none(),
            },
            MappedState::Unresolved { per, fluid } => Self {
                item: None,
                item_id: None,
                units: u32::try_from(*per).unwrap_or(u32::MAX),
                fluid: *fluid,
                companion_only: false,
                unresolved: true,
            },
        }
    }

    /// Single-state auto-placement is offered only for non-fluid, non-companion states with a
    /// resolved live item and positive item cost (double slabs / layered blocks charge `units`).
    pub fn key(&self) -> Option<ItemKey> {
        self.item
    }

    pub fn item_id(&self) -> Option<&str> {
        self.item_id.as_deref()
    }

    pub fn placeable(&self) -> bool {
        self.item.is_some()
            && self.units > 0
            && !self.fluid
            && !self.companion_only
            && !self.unresolved
    }

    pub fn pause_reason(&self) -> PlacePause {
        if self.fluid || self.companion_only || self.unresolved || self.item.is_none() {
            PlacePause::UnsupportedBlock
        } else {
            PlacePause::NoCandidate
        }
    }
}

/// Why the auto-placer is waiting instead of writing anything. Surfaced in HUD and throttled chat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacePause {
    DisabledByPolicy,
    OtherDimension,
    NotAlive,
    Spectator,
    MayNotBuild,
    OutOfReach,
    LayerDone,
    NoCandidate,
    MissingItem,
    OnlySpecialItems,
    Obstructed,
    CannotSurvive,
    NoSupportFace,
    UnsupportedBlock,
    WorldBorder,
    Protected,
    Vetoed,
    Unloaded,
    Busy,
    /// Wrong blocks remain in reach, but wrong-block replacement is switched off.
    WrongOff,
    /// Wrong block needs a harvest tool in hand or hotbar so Survival drops are not lost.
    NeedsTool,
    /// Wrong block is unbreakable, a block entity, or refused normal mining; left untouched.
    UnsafeBreak,
    /// Easy Place aimed at a cell already occupied by a wrong block; never broken by a click.
    WrongPresent,
}

impl PlacePause {
    /// Stable short code for HUD signatures (never shown raw to players).
    pub fn code(self) -> &'static str {
        match self {
            Self::DisabledByPolicy => "policy",
            Self::OtherDimension => "dim",
            Self::NotAlive => "dead",
            Self::Spectator => "spectator",
            Self::MayNotBuild => "build",
            Self::OutOfReach => "reach",
            Self::LayerDone => "done",
            Self::NoCandidate => "none",
            Self::MissingItem => "item",
            Self::OnlySpecialItems => "special",
            Self::Obstructed => "blocked",
            Self::CannotSurvive => "support",
            Self::NoSupportFace => "face",
            Self::UnsupportedBlock => "special-block",
            Self::WorldBorder => "border",
            Self::Protected => "protected",
            Self::Vetoed => "veto",
            Self::Unloaded => "chunk",
            Self::Busy => "busy",
            Self::WrongOff => "wrong-off",
            Self::NeedsTool => "tool",
            Self::UnsafeBreak => "no-break",
            Self::WrongPresent => "wrong-present",
        }
    }
}

/// One in-progress fair dig of a wrong block. At most one exists per player: like holding LMB on a
/// single block, each server tick adds that tick's `PlayerRef::destroy_progress` share until `1.0`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MineTarget {
    pub pos: [i32; 3],
    pub revision: u64,
    /// Exact live wrong state when digging started; any change cancels or completes the dig.
    pub wrong: GameState,
    /// Hotbar slot `0..=8` auto-selected for harvesting (`None` = player's own slot was kept).
    pub tool_slot: Option<u32>,
    /// Player's selected hotbar slot before `tool_slot` was chosen; restored when still on ours.
    pub restore_slot: Option<u32>,
    pub progress_micro: u64,
    pub ticks: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MineStep {
    Continue { stage: i32, swing: bool },
    Ready,
    NoProgress,
    TimedOut,
}

/// Quantize one tick's `destroy_progress` share to millionths (`0` for non-finite / `<= 0`).
pub fn mine_step_micro(step: f32) -> u32 {
    if !step.is_finite() || step <= 0.0 {
        return 0;
    }
    if step >= 1.0 {
        return MINE_DONE_MICRO as u32;
    }
    // `MINE_DONE_MICRO` is 1_000_000 (< 2^53), exactly representable in `f64`.
    ((f64::from(step) * (MINE_DONE_MICRO as f64)).round() as u64).clamp(1, MINE_DONE_MICRO) as u32
}

/// Vanilla `ServerLevel.destroyBlockProgress` crack stage `0..=9` for accumulated progress.
pub fn crack_stage(progress_micro: u64) -> i32 {
    ((progress_micro.min(MINE_DONE_MICRO) * 10) / MINE_DONE_MICRO).min(9) as i32
}

impl MineTarget {
    pub fn start(
        pos: [i32; 3],
        revision: u64,
        wrong: GameState,
        tool_slot: Option<u32>,
        restore_slot: Option<u32>,
    ) -> Self {
        Self {
            pos,
            revision,
            wrong,
            tool_slot,
            restore_slot,
            progress_micro: 0,
            ticks: 0,
        }
    }

    pub fn percent(&self) -> u32 {
        ((self.progress_micro.min(MINE_DONE_MICRO) * 100) / MINE_DONE_MICRO) as u32
    }

    pub fn advance(&mut self, step: f32) -> MineStep {
        advance_progress(&mut self.progress_micro, &mut self.ticks, step)
    }
}

/// Host-free dig accumulator shared by [`MineTarget::advance`] and unit tests.
pub fn advance_progress(progress_micro: &mut u64, ticks: &mut u32, step: f32) -> MineStep {
    *ticks = ticks.saturating_add(1);
    if *ticks > MAX_MINE_TICKS {
        return MineStep::TimedOut;
    }
    let add = mine_step_micro(step);
    if add == 0 {
        return MineStep::NoProgress;
    }
    *progress_micro = progress_micro.saturating_add(u64::from(add));
    if *progress_micro >= MINE_DONE_MICRO {
        MineStep::Ready
    } else {
        MineStep::Continue {
            stage: crack_stage(*progress_micro),
            swing: *ticks == 1 || ticks.is_multiple_of(MINE_SWING_INTERVAL),
        }
    }
}

/// Stable negative breaker id (`i32::MIN + 1..=-2`) for this player's crack packets, never `-1`
/// (clear) and never colliding with live non-negative entity ids.
pub fn breaker_id(uuid: u128) -> i32 {
    let folded = (uuid as u64) ^ ((uuid >> 64) as u64);
    -(((folded as i32) & 0x3FFF_FFFF) + 2)
}

/// Cap configured reach by the player's live `minecraft:block_interaction_range` attribute when
/// readable (Survival 4.5, Creative 5.0, or reduced by modifiers); never widens configured reach.
pub fn effective_break_reach(configured: f64, attribute: Option<f64>) -> f64 {
    match attribute {
        Some(v) if v.is_finite() && v > 0.0 => configured.min(v),
        _ => configured,
    }
}

/// Conservative single-block dig reach: eye within `reach` of the wrong block's AABB and within
/// `reach + 0.75` of its centre (same centre cap as [`within_reach`]).
pub fn within_break_reach(eye: [f64; 3], pos: [i32; 3], reach: f64) -> bool {
    if !reach.is_finite() || reach <= 0.0 || !eye.iter().all(|v| v.is_finite()) {
        return false;
    }
    let center = pos.map(|c| f64::from(c) + 0.5);
    let cd2: f64 = (0..3).map(|i| (eye[i] - center[i]).powi(2)).sum();
    block_aabb_dist2(eye, pos) <= reach * reach && cd2 <= (reach + 0.75) * (reach + 0.75)
}

/// Decide whether to keep the held slot (`Ok(None)`), switch to a harvesting hotbar slot
/// (`Ok(Some(0..=8))`), or refuse because Survival loot needs a tool no hotbar slot provides.
/// `hotbar_correct` lists `(slot, is_correct_tool_for_drops)` for hotbar slots `0..=8` only.
pub fn choose_tool_slot(
    held_harvests: bool,
    requires_tool: bool,
    hotbar_correct: &[(u32, bool)],
) -> Result<Option<u32>, PlacePause> {
    if held_harvests || !requires_tool {
        return Ok(None);
    }
    hotbar_correct
        .iter()
        .find(|&&(slot, ok)| slot < 9 && ok)
        .map(|&(slot, _)| Some(slot))
        .ok_or(PlacePause::NeedsTool)
}

/// Creative wrong-block breaks respect vanilla's 5-tick break delay; Survival uses dig progress.
pub fn creative_break_ready(infinite: bool, now: u64, last_break_tick: u64) -> bool {
    !infinite
        || last_break_tick == 0
        || now.saturating_sub(last_break_tick) >= CREATIVE_BREAK_INTERVAL
}

/// Per-session auto-placer state. Deliberately **not** part of `SavedPlacement`: rejoining or
/// restoring a placement always starts with `enabled == false`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AutoState {
    pub enabled: bool,
    pub last_run_tick: u64,
    pub cursor: usize,
    pub placed_total: u64,
    pub last_placed_tick: u64,
    /// Set by `record_placed` and consumed once by the next snapshot: resets the rotation cursor
    /// after progress, then rotates fairly only across unproductive passes.
    pub placed_last_pass: bool,
    pub pause: Option<PlacePause>,
    pub pause_item: Option<String>,
    pub last_notice: Option<(PlacePause, String)>,
    pub last_notice_tick: u64,
    pub interval_override: Option<u32>,
    pub burst_override: Option<u32>,
    /// Active fair dig of one wrong block (`None` when placing missing cells or idle).
    pub mining: Option<MineTarget>,
    pub replaced_total: u64,
    pub last_break_tick: u64,
}

impl AutoState {
    pub fn stop(&mut self) {
        self.enabled = false;
        self.cursor = 0;
        self.placed_last_pass = false;
        self.pause = None;
        self.pause_item = None;
        self.mining = None;
        self.last_notice = None;
    }

    pub fn mark_run(&mut self, now: u64) {
        self.last_run_tick = now;
    }

    pub fn interval(&self, default: u32) -> u32 {
        self.interval_override
            .unwrap_or(default)
            .clamp(MIN_AUTO_INTERVAL, MAX_AUTO_INTERVAL)
    }

    pub fn burst(&self, default: u32) -> usize {
        self.burst_override
            .unwrap_or(default)
            .clamp(MIN_AUTO_BURST, MAX_AUTO_BURST) as usize
    }

    pub fn due(&self, now: u64, default_interval: u32) -> bool {
        self.enabled
            && now.saturating_sub(self.last_run_tick) >= u64::from(self.interval(default_interval))
    }

    pub fn record_placed(&mut self, count: usize, now: u64) {
        if count == 0 {
            return;
        }
        self.placed_total = self.placed_total.saturating_add(count as u64);
        self.last_placed_tick = now;
        self.placed_last_pass = true;
        self.pause = None;
        self.pause_item = None;
        // Real progress starts a fresh episode: the next stall announces once, never on a timer.
        self.last_notice = None;
    }

    pub fn record_replaced(&mut self, count: usize, now: u64) {
        if count == 0 {
            return;
        }
        self.replaced_total = self.replaced_total.saturating_add(count as u64);
        self.last_break_tick = now;
        self.placed_last_pass = true;
        self.pause = None;
        self.pause_item = None;
        self.last_notice = None;
    }

    /// Record a pause; returns `true` at most once per new `(pause, item)` stall episode.
    /// An unchanged pause stays in the HUD / action bar only — never re-spammed to chat.
    pub fn record_pause(&mut self, pause: PlacePause, item: Option<String>, now: u64) -> bool {
        let key = (pause, item.clone().unwrap_or_default());
        let changed = self.pause != Some(pause) || self.pause_item != item;
        self.pause = Some(pause);
        self.pause_item = item;
        let should_notice = changed
            && self.last_notice.as_ref() != Some(&key)
            && (self.last_notice.is_none()
                || now.saturating_sub(self.last_notice_tick) >= PAUSE_FLAP_MIN_INTERVAL);
        if should_notice {
            self.last_notice = Some(key);
            self.last_notice_tick = now;
        }
        should_notice
    }
}

/// Clicked face (`BlockHitResult.getDirection`) on the support block at `pos + offset`:
/// clicking the top of the block below (`offset = [0, -1, 0]`) uses `BlockFace::Up`.
pub fn face_from_offset(offset: [i32; 3]) -> Option<BlockFace> {
    match offset {
        [0, -1, 0] => Some(BlockFace::Up),
        [0, 1, 0] => Some(BlockFace::Down),
        [0, 0, -1] => Some(BlockFace::South),
        [0, 0, 1] => Some(BlockFace::North),
        [-1, 0, 0] => Some(BlockFace::East),
        [1, 0, 0] => Some(BlockFace::West),
        _ => None,
    }
}

/// Squared distance from `point` to the closed unit block box `[pos, pos + 1]`.
pub fn block_aabb_dist2(point: [f64; 3], pos: [i32; 3]) -> f64 {
    let mut sum = 0.0f64;
    for axis in 0..3 {
        let lo = f64::from(pos[axis]);
        let hi = lo + 1.0;
        let p = point[axis];
        let d = if p < lo {
            lo - p
        } else if p > hi {
            p - hi
        } else {
            0.0
        };
        sum += d * d;
    }
    sum
}

pub fn reach_blocks(tenths: u32) -> f64 {
    f64::from(tenths.clamp(MIN_REACH_TENTHS, MAX_REACH_TENTHS)) / 10.0
}

/// Conservative reach check: the eye must be within `reach` of *both* the placed cell's AABB and
/// the clicked support block's AABB, and no farther than `reach + 0.75` from the placed centre
/// (so clicking the far corner of an adjacent block never stretches reach diagonally).
pub fn within_reach(eye: [f64; 3], pos: [i32; 3], support: [i32; 3], reach: f64) -> bool {
    if !reach.is_finite() || reach <= 0.0 || !eye.iter().all(|v| v.is_finite()) {
        return false;
    }
    let r2 = reach * reach;
    let center = pos.map(|c| f64::from(c) + 0.5);
    let cd2: f64 = (0..3).map(|i| (eye[i] - center[i]).powi(2)).sum();
    let center_cap = (reach + 0.75) * (reach + 0.75);
    block_aabb_dist2(eye, pos) <= r2
        && block_aabb_dist2(eye, support) <= r2
        && cd2 <= center_cap
}

/// Cheap broad-phase box test before any `f64` scoring (`reach + 1` per axis, saturating).
pub fn in_reach_box(pos: [i32; 3], feet: [i32; 3], reach_tenths: u32) -> bool {
    let pad = i64::from(reach_tenths.clamp(MIN_REACH_TENTHS, MAX_REACH_TENTHS) / 10) + 3;
    (0..3).all(|i| (i64::from(pos[i]) - i64::from(feet[i])).abs() <= pad)
}

/// Vanilla `WorldBorder.isWithinBounds(BlockPos)` on `[min_x, min_z, max_x, max_z]`.
pub fn within_border(pos: [i32; 3], border: [f64; 4]) -> bool {
    let x = f64::from(pos[0]);
    let z = f64::from(pos[2]);
    x >= border[0] && x < border[2] && z >= border[1] && z < border[3]
}

/// Deterministic candidate order (derived `Ord` compares fields in declaration order): active
/// primary layer first, then blocks in front of the camera (`behind == 0`), then nearest AABB
/// distance, then view alignment, then world coordinates. Ties never depend on hash order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct CellRank {
    pub tier: u8,
    pub behind: u8,
    pub dist_micro: i64,
    pub neg_dot_milli: i32,
    pub pos: [i32; 3],
}

pub fn rank_cell(
    eye: [f64; 3],
    view: [f64; 3],
    pos: [i32; 3],
    primary_layer: bool,
) -> CellRank {
    let center = pos.map(|c| f64::from(c) + 0.5);
    let delta = [eye[0] - center[0], eye[1] - center[1], eye[2] - center[2]];
    let len = (delta[0] * delta[0] + delta[1] * delta[1] + delta[2] * delta[2]).sqrt();
    let dot = if len > 1.0e-6 && view.iter().all(|v| v.is_finite()) {
        // `delta` points from target to eye, so looking at the target means `view . (-delta) > 0`.
        -((view[0] * delta[0] + view[1] * delta[1] + view[2] * delta[2]) / len)
    } else {
        0.0
    };
    let d2 = block_aabb_dist2(eye, pos);
    CellRank {
        tier: u8::from(!primary_layer),
        behind: u8::from(dot < -0.25 && d2 > 2.25),
        neg_dot_milli: (-dot.clamp(-1.0, 1.0) * 1_000.0) as i32,
        dist_micro: (d2.max(0.0) * 1_000_000.0).min(i64::MAX as f64) as i64,
        pos,
    }
}

/// Outcome of matching plain (component-free, undamaged) stacks of the required item.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Consumption {
    /// `(slot, take)` entries summing to the exact item cost, outside Creative.
    Consume(Vec<(u32, u32)>),
    /// At least one plain item is present; Creative consumes nothing.
    Infinite,
    /// Not enough plain items (`plain` carried; `special` renamed/container/damaged stacks skipped).
    Missing { plain: u32, special: u32 },
}

/// Hotbar `0..=8`, main grid `9..=35` and offhand `40` only; armor `36..=39` can never place.
pub fn usable_slot(slot: u32) -> bool {
    slot < 36 || slot == 40
}

/// Selection order mirroring how a builder holds materials: hotbar first, offhand, then main grid.
pub fn slot_priority(slot: u32) -> u32 {
    match slot {
        0..=8 => slot,
        40 => 9,
        s => s.saturating_add(1),
    }
}

/// Greedily reserve `units` from plain stacks. Never plans a partial write: either the full
/// `units` cost is covered in one atomic plan or nothing is touched.
pub fn plan_consumption(
    offers: &[(u32, u32, bool)],
    units: u32,
    infinite: bool,
) -> Consumption {
    let mut ordered: Vec<(u32, u32)> = offers
        .iter()
        .copied()
        .filter(|&(slot, count, plain)| plain && usable_slot(slot) && count > 0)
        .map(|(slot, count, _)| (slot, count))
        .collect();
    let plain_total = ordered
        .iter()
        .fold(0u32, |acc, &(_, n)| acc.saturating_add(n));
    let special_total = offers
        .iter()
        .filter(|&&(slot, _, plain)| !plain && usable_slot(slot))
        .fold(0u32, |acc, &(_, n, _)| acc.saturating_add(n));
    if plain_total == 0 || (units == 0 && !infinite) {
        return Consumption::Missing {
            plain: plain_total,
            special: special_total,
        };
    }
    if infinite {
        return Consumption::Infinite;
    }
    if plain_total < units {
        return Consumption::Missing {
            plain: plain_total,
            special: special_total,
        };
    }
    ordered.sort_by_key(|&(slot, _)| (slot_priority(slot), slot));
    let mut left = units;
    let mut takes = Vec::new();
    for (slot, count) in ordered {
        if left == 0 {
            break;
        }
        let take = count.min(left);
        takes.push((slot, take));
        left -= take;
    }
    if left == 0 {
        Consumption::Consume(takes)
    } else {
        Consumption::Missing {
            plain: plain_total,
            special: special_total,
        }
    }
}

/// Highest walkable surface `Y` near the feet: first `y` from `feet + up` down to `feet - down`
/// whose cell is open (air/replaceable) over a solid non-replaceable support at `y - 1`.
/// `up` and `down` are clamped so callers can never turn this into a column scan.
pub fn pick_ground_y(
    feet_y: i32,
    up: i32,
    down: i32,
    mut open: impl FnMut(i32) -> bool,
    mut solid_below: impl FnMut(i32) -> bool,
) -> i32 {
    let top = i64::from(feet_y) + i64::from(up.clamp(0, 2));
    let bottom = i64::from(feet_y) - i64::from(down.clamp(0, 16));
    let mut y = top;
    while y >= bottom {
        let Ok(cy) = i32::try_from(y) else {
            y -= 1;
            continue;
        };
        if open(cy) && i32::try_from(y - 1).is_ok_and(&mut solid_below) {
            return cy;
        }
        y -= 1;
    }
    feet_y
}

/// Origin `Y` that puts the schematic's lowest non-air layer (`lowest_world_y`) on `surface_y + dy`.
pub fn ground_origin_y(
    surface_y: i32,
    dy: i32,
    origin_y: i32,
    lowest_world_y: i32,
) -> Option<i32> {
    let bottom_offset = i64::from(lowest_world_y) - i64::from(origin_y);
    let next = i64::from(surface_y) + i64::from(dy) - bottom_offset;
    i32::try_from(next).ok()
}

/// Ring cursor over `total` matching cells: returns the visit cap so large layers rotate fairly
/// instead of re-probing only their first `cap` cells forever.
pub fn rotating_window(total: usize, cursor: &mut usize, cap: usize) -> (usize, usize) {
    if total == 0 || cap == 0 {
        return (0, 0);
    }
    let start = *cursor % total;
    let count = total.min(cap);
    *cursor = start.saturating_add(count) % total;
    (start, count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn costs_and_companions_gate_single_state_placement() {
        assert!(!PlaceCost::default().placeable());
        assert!(PlaceCost::from_mapped(&MappedState::Skip, None).companion_only);
        let slab2 = PlaceCost {
            item: None,
            units: 2,
            ..PlaceCost::default()
        };
        assert!(!slab2.placeable(), "unresolved item key");
        assert_eq!(slab2.pause_reason(), PlacePause::UnsupportedBlock);
        let fluid = PlaceCost {
            units: 1,
            fluid: true,
            unresolved: false,
            ..PlaceCost::default()
        };
        assert!(!fluid.placeable());
        let huge = PlaceCost::from_mapped(
            &MappedState::Unresolved {
                per: u64::MAX,
                fluid: false,
            },
            None,
        );
        assert_eq!(huge.units, u32::MAX);
        assert!(huge.unresolved);
    }

    #[test]
    fn auto_state_defaults_off_and_announces_each_stall_once_without_chat_spam() {
        let mut st = AutoState::default();
        assert!(!st.enabled);
        assert!(!st.due(100, DEFAULT_AUTO_INTERVAL));
        st.enabled = true;
        st.last_run_tick = 100;
        assert!(!st.due(101, 2));
        assert!(st.due(102, 2));
        assert_eq!(st.interval(99), MAX_AUTO_INTERVAL);
        assert_eq!(st.burst(0), MIN_AUTO_BURST as usize);
        st.burst_override = Some(99);
        assert_eq!(st.burst(1), MAX_AUTO_BURST as usize);

        assert!(st.record_pause(PlacePause::MissingItem, Some("minecraft:stone".into()), 10));
        assert!(!st.record_pause(PlacePause::MissingItem, Some("minecraft:stone".into()), 20));
        assert!(
            !st.record_pause(PlacePause::OutOfReach, None, 25),
            "a second distinct reason inside the 20t anti-flap window stays in HUD only"
        );
        assert!(
            !st.record_pause(PlacePause::OutOfReach, None, 10_000),
            "an unchanged pause never re-notifies in chat, even long after 100 ticks"
        );
        st.pause = Some(PlacePause::Busy);
        assert!(
            !st.record_pause(PlacePause::MissingItem, Some("minecraft:stone".into()), 10_010),
            "flapping back to the already-notified reason stays in HUD only"
        );
        assert!(
            st.record_pause(PlacePause::OutOfReach, None, 10_030),
            "a distinct reason suppressed by the flap window announces once once it settles"
        );
        assert!(!st.record_pause(PlacePause::OutOfReach, None, 10_500));
        assert!(st.record_pause(PlacePause::UnsupportedBlock, None, 10_520));
        assert!(!st.record_pause(PlacePause::UnsupportedBlock, None, 10_900));

        st.record_placed(2, 11_000);
        assert!(st.placed_last_pass);
        assert_eq!(st.placed_total, 2);
        assert_eq!(st.pause, None);
        assert!(
            st.record_pause(PlacePause::MissingItem, Some("minecraft:stone".into()), 11_001),
            "progress opens a new stall episode: one fresh notice, then quiet"
        );
        assert!(!st.record_pause(PlacePause::MissingItem, Some("minecraft:stone".into()), 11_500));
        st.stop();
        assert!(!st.enabled);
        assert!(st.last_notice.is_none(), "stop -> start announces a fresh episode once");
    }

    #[test]
    fn support_offsets_map_to_the_clicked_face_pointing_back_at_target() {
        for (off, expected) in [
            ([0, -1, 0], BlockFace::Up),
            ([0, 1, 0], BlockFace::Down),
            ([0, 0, -1], BlockFace::South),
            ([0, 0, 1], BlockFace::North),
            ([-1, 0, 0], BlockFace::East),
            ([1, 0, 0], BlockFace::West),
        ] {
            assert_eq!(face_from_offset(off), Some(expected));
        }
        assert_eq!(face_from_offset([1, 1, 0]), None);
        assert_eq!(face_from_offset([0, 0, 0]), None);
    }

    #[test]
    fn reach_uses_block_aabb_and_center_cap_with_negative_coords() {
        let eye = [0.5, 1.62, 0.5];
        assert_eq!(block_aabb_dist2(eye, [0, 1, 0]), 0.0);
        assert!(within_reach(eye, [0, 0, 0], [0, -1, 0], 4.5));
        assert!(within_reach(eye, [3, 1, 0], [3, 0, 0], 4.5));
        assert!(!within_reach(eye, [4, 2, 0], [4, 1, 0], 2.0));
        assert!(!within_reach(eye, [8, 1, 0], [8, 0, 0], 4.5));
        assert!(!within_reach([f64::NAN, 0.0, 0.0], [0, 0, 0], [0, -1, 0], 4.5));
        assert!(!within_reach(eye, [0, 0, 0], [0, -1, 0], f64::INFINITY));
        assert!(within_reach([-10.2, -59.0, 3.8], [-11, -60, 3], [-11, -61, 3], 2.0));
        assert!(!within_reach([-10.2, -59.0, 3.8], [-14, -60, 3], [-14, -61, 3], 2.0));
        assert!(in_reach_box([-14, -60, 3], [-11, -60, 3], 45));
        assert!(!in_reach_box([i32::MAX, 0, 0], [0, 0, 0], 50));
        assert_eq!(reach_blocks(0), 2.0);
        assert_eq!(reach_blocks(999), 5.0);
    }

    #[test]
    fn border_and_candidate_ranking_are_deterministic() {
        let border = [-10.0, -20.0, 10.0, 20.0];
        assert!(within_border([-10, 64, -20], border));
        assert!(within_border([9, 64, 19], border));
        assert!(!within_border([10, 64, 0], border));
        assert!(!within_border([0, 64, -21], border));

        let eye = [0.5, 1.6, 0.5];
        let view = [1.0, 0.0, 0.0];
        let front = rank_cell(eye, view, [3, 1, 0], true);
        let behind = rank_cell(eye, view, [-3, 1, 0], true);
        let other_layer = rank_cell(eye, view, [1, 1, 0], false);
        let near = rank_cell(eye, view, [1, 1, 0], true);
        assert!(front < behind);
        assert!(near < other_layer);
        assert!(near < front);
    }

    #[test]
    fn consumption_requires_real_plain_items_and_handles_multi_unit_costs() {
        // Hotbar slot 0 has 1 slab, main slot 12 has 3, offhand 40 has 64, armor 37 has 64.
        let offers = [(12, 3, true), (37, 64, true), (40, 64, true), (0, 1, true)];
        assert_eq!(
            plan_consumption(&offers, 2, false),
            Consumption::Consume(vec![(0, 1), (40, 1)]),
            "hotbar then offhand before main grid"
        );
        // Without offhand, double slab spans hotbar + main grid exactly.
        let no_offhand = [(12, 3, true), (37, 64, true), (0, 1, true)];
        assert_eq!(
            plan_consumption(&no_offhand, 2, false),
            Consumption::Consume(vec![(0, 1), (12, 1)])
        );
        assert_eq!(
            plan_consumption(&no_offhand, 5, false),
            Consumption::Missing { plain: 4, special: 0 },
            "armor slot 37 never counts"
        );
        // A filled shulker box / renamed stack is special: never silently emptied of NBT.
        let special = [(0, 1, false), (5, 2, true)];
        assert_eq!(
            plan_consumption(&special, 3, false),
            Consumption::Missing { plain: 2, special: 1 }
        );
        // Creative still requires a real plain item in inventory, but consumes zero.
        assert_eq!(plan_consumption(&special, 3, true), Consumption::Infinite);
        assert_eq!(
            plan_consumption(&[(0, 1, false)], 1, true),
            Consumption::Missing { plain: 0, special: 1 }
        );
        assert_eq!(
            plan_consumption(&[], 1, false),
            Consumption::Missing { plain: 0, special: 0 }
        );
        assert!(!usable_slot(36) && !usable_slot(39) && !usable_slot(41));
        assert!(usable_slot(0) && usable_slot(35) && usable_slot(40));
    }

    #[test]
    fn ground_alignment_accounts_for_empty_bottom_layers() {
        // Standing on grass top at Y=-60, air above, solid below.
        let y = pick_ground_y(-59, 2, 16, |y| y >= -60, |y| y <= -61);
        assert_eq!(y, -60);
        // Already inside solid ground: surface above feet is found within +2.
        let y = pick_ground_y(-61, 2, 16, |y| y >= -59, |y| y <= -60);
        assert_eq!(y, -59);
        // No ground nearby: falls back to feet.
        assert_eq!(pick_ground_y(100, 2, 16, |_| true, |_| false), 100);

        // Schematic origin Y=64, first non-air layer at world Y=65 (one empty bottom layer):
        // placing that first layer on surface -60 moves origin to -61 (not -60 or -59).
        assert_eq!(ground_origin_y(-60, 0, 64, 65), Some(-61));
        assert_eq!(ground_origin_y(-60, -1, 64, 64), Some(-61));
        assert_eq!(ground_origin_y(i32::MAX, 1, i32::MIN, i32::MAX), Some(-2_147_483_647));
        assert_eq!(ground_origin_y(i32::MAX, 10, i32::MAX, i32::MIN), None);
    }

    #[test]
    fn rotating_cursor_visits_every_cell_across_ticks() {
        let mut cursor = 0usize;
        let mut seen = Vec::new();
        for _ in 0..5 {
            let (start, count) = rotating_window(5, &mut cursor, 2);
            for i in 0..count {
                seen.push((start + i) % 5);
            }
        }
        seen.sort_unstable();
        assert_eq!(seen, vec![0, 0, 1, 1, 2, 2, 3, 3, 4, 4]);
        assert_eq!(rotating_window(0, &mut cursor, 4), (0, 0));
    }

    #[test]
    fn mining_quantization_stages_and_timeouts_follow_vanilla_progress() {
        assert_eq!(mine_step_micro(f32::NAN), 0);
        assert_eq!(mine_step_micro(f32::INFINITY), 0);
        assert_eq!(mine_step_micro(0.0), 0);
        assert_eq!(mine_step_micro(-0.5), 0);
        assert_eq!(mine_step_micro(1.0), MINE_DONE_MICRO as u32);
        assert_eq!(mine_step_micro(12.0), MINE_DONE_MICRO as u32);
        assert_eq!(mine_step_micro(1.0e-9), 1, "tiny positive modded progress never stalls at 0");
        assert_eq!(crack_stage(0), 0);
        assert_eq!(crack_stage(99_999), 0);
        assert_eq!(crack_stage(100_000), 1);
        assert_eq!(crack_stage(550_000), 5);
        assert_eq!(crack_stage(999_999), 9);
        assert_eq!(crack_stage(MINE_DONE_MICRO), 9);
        assert_eq!(crack_stage(u64::MAX), 9);

        // Torch / flower / tall plant instant break: >= 1.0 on the first hit is Ready at tick 1.
        let mut acc = 0u64;
        let mut ticks = 0u32;
        assert_eq!(advance_progress(&mut acc, &mut ticks, 1.5), MineStep::Ready);
        assert_eq!(ticks, 1);

        // Dirt by hand: hardness 0.5 -> 1 / (0.5 * 30) = 1/15 per tick -> 15 ticks (0.75 s).
        let mut acc = 0u64;
        let mut ticks = 0u32;
        let mut swings = 0u32;
        let mut last_stage = -1;
        let final_step = loop {
            let step = advance_progress(&mut acc, &mut ticks, 1.0 / 15.0);
            match step {
                MineStep::Continue { stage, swing } => {
                    assert!((0..=9).contains(&stage) && stage >= last_stage);
                    last_stage = stage;
                    swings += u32::from(swing);
                    assert!(ticks < 15, "dirt by hand must not finish early");
                }
                done => break done,
            }
        };
        assert_eq!(final_step, MineStep::Ready);
        assert_eq!(ticks, 15);
        assert!((4..=5).contains(&swings), "initial swing + every 4th tick");
        assert_eq!(advance_progress(&mut acc, &mut ticks, 0.0), MineStep::NoProgress);

        let mut acc = 0u64;
        let mut ticks = MAX_MINE_TICKS;
        assert_eq!(
            advance_progress(&mut acc, &mut ticks, 0.001),
            MineStep::TimedOut,
            "beyond the 30 s cap aborts safely instead of grinding forever"
        );
    }

    #[test]
    fn tool_selection_reach_caps_and_creative_delay_are_conservative() {
        assert_eq!(choose_tool_slot(true, true, &[]), Ok(None));
        assert_eq!(
            choose_tool_slot(false, false, &[]),
            Ok(None),
            "empty hand may mine blocks that need no tool (dirt, wood) at vanilla speed"
        );
        assert_eq!(choose_tool_slot(false, true, &[]), Err(PlacePause::NeedsTool));
        assert_eq!(
            choose_tool_slot(false, true, &[(0, false), (3, true), (4, true), (12, true)]),
            Ok(Some(3)),
            "first correct hotbar tool wins; main-grid slot 12 is never auto-moved"
        );
        assert_eq!(
            choose_tool_slot(false, true, &[(12, true)]),
            Err(PlacePause::NeedsTool)
        );

        assert_eq!(effective_break_reach(4.5, Some(4.5)), 4.5);
        assert_eq!(effective_break_reach(5.0, Some(4.5)), 4.5);
        assert_eq!(effective_break_reach(4.5, Some(2.0)), 2.0);
        assert_eq!(effective_break_reach(4.5, Some(6.0)), 4.5);
        assert_eq!(effective_break_reach(4.5, Some(f64::NAN)), 4.5);
        assert_eq!(effective_break_reach(4.5, Some(0.0)), 4.5);
        assert_eq!(effective_break_reach(4.5, None), 4.5);
        let eye = [0.5, 1.62, 0.5];
        assert!(within_break_reach(eye, [2, 1, 0], 4.5));
        assert!(
            within_break_reach(eye, [2, 1, 0], 1.5),
            "closed AABB face at exactly 1.5 blocks from the eye is inclusive"
        );
        assert!(!within_break_reach(eye, [2, 1, 0], 1.49));
        assert!(!within_break_reach(eye, [3, 1, 0], 1.5));
        assert!(!within_break_reach(eye, [8, 1, 0], 4.5));
        assert!(
            !within_break_reach([1.0, 1.0, 1.0], [1, 1, 1], 0.1),
            "corner eye has AABB dist 0 <= 0.1 but centre dist ~0.866 exceeds reach + 0.75 (0.85)"
        );

        assert!(creative_break_ready(false, 11, 10), "Survival ignores creative delay");
        assert!(creative_break_ready(true, 10, 0));
        assert!(!creative_break_ready(true, 14, 10));
        assert!(creative_break_ready(true, 15, 10));
    }

    #[test]
    fn breaker_ids_are_stable_negative_and_never_clear_sentinel() {
        for uuid in [0u128, 1, u128::MAX, 0x0123_4567_89ab_cdef_fedc_ba98_7654_3210] {
            let id = breaker_id(uuid);
            assert_eq!(id, breaker_id(uuid));
            assert!((-0x4000_0001..=-2).contains(&id));
            assert_ne!(id, -1);
            assert!(id < 0);
        }
        let mut st = AutoState {
            enabled: true,
            ..AutoState::default()
        };
        st.record_replaced(2, 50);
        assert_eq!(st.replaced_total, 2);
        assert_eq!(st.last_break_tick, 50);
        assert!(st.placed_last_pass);
        st.record_replaced(0, 60);
        assert_eq!(st.last_break_tick, 50);
        st.stop();
        assert!(!st.enabled);
        assert!(st.mining.is_none());
        assert_eq!(st.replaced_total, 2);
    }
}

//! Game-independent hologram geometry, section indexing, Litematica overlay colours and the
//! bounded `HoloSync` wire payload. No `ClientHost` or world access lives here so every rule is
//! unit-testable on any host before Starling's renderer ever sees a batch.

use std::collections::BTreeMap;
use std::collections::btree_map::Entry;

use schem_core::placement::{LayerMode, Placement};
use schem_core::plan;
use schem_core::schematic::BlockState as SchemState;
use schem_core::transform::{Mirror, Rotation};
use schem_core::verify::Status as VerifyStatus;

/// Upper bound on unique non-air cells indexed for client hologram rendering (~2.4 MiB of cells).
/// Material plans and the HUD are unaffected when a gigantic schematic exceeds this index budget.
pub const MAX_INDEXED_CELLS: usize = 150_000;
/// Outward nudge (blocks) that keeps unlit overlay quads off coplanar world / ghost faces.
pub const OVERLAY_EPS: f64 = 0.003;

/// Neighbour offsets in `ModelInstance::hidden_faces` bit order (`Direction`):
/// down, up, north, south, west, east — bits `0..=5`.
pub const FACE_OFFSETS: [[i32; 3]; 6] = [
    [0, -1, 0],
    [0, 1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum HoloMode {
    /// Draw cells inside the session's `LayerMode` (`All`, `Single`, `Above`, `Below`, `Range`).
    #[default]
    Layer = 0,
    /// Draw every Y layer, still bounded by radius and per-frame copy/quad budgets.
    All = 1,
    /// Hide the world hologram (placement box included) without unloading the session.
    Off = 2,
}

impl HoloMode {
    pub fn from_u32(v: u32) -> Self {
        match v {
            1 => Self::All,
            2 => Self::Off,
            _ => Self::Layer,
        }
    }

    pub fn contains(self, layer: LayerMode, y: i32) -> bool {
        match self {
            Self::Layer => layer.contains(y),
            Self::All => true,
            Self::Off => false,
        }
    }

    /// Conservative section test: a `16`-tall section whose `[oy, oy + 15]` cannot contain an
    /// enabled `Y` never needs world reads until the mode or layer changes.
    pub fn section_intersects(self, layer: LayerMode, origin: [i32; 3]) -> bool {
        match self {
            Self::Off => false,
            Self::All => true,
            Self::Layer => match layer {
                LayerMode::All => true,
                LayerMode::Single(y) => {
                    let lo = i64::from(origin[1]);
                    let hi = lo + 15;
                    lo <= i64::from(y) && i64::from(y) <= hi
                }
                LayerMode::Above(y) => i64::from(origin[1]) + 15 >= i64::from(y),
                LayerMode::Below(y) => i64::from(origin[1]) <= i64::from(y),
                LayerMode::Range(a, b) => {
                    let lo = i64::from(origin[1]);
                    let hi = lo + 15;
                    lo <= i64::from(a.max(b)) && hi >= i64::from(a.min(b))
                }
            },
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum PlacedStyle {
    /// Litematica's faint green tint (`0x2011FF11` at a 30% overlay opacity reference).
    #[default]
    Faint = 0,
    /// Leave correctly placed blocks untouched.
    Hidden = 1,
}

impl PlacedStyle {
    pub fn from_u32(v: u32) -> Self {
        if v == 1 { Self::Hidden } else { Self::Faint }
    }
}

/// How strongly verifier colours sit on top of true block-state ghost models.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum TintMode {
    /// True-colour translucent block models only: zero verifier face quads.
    Models = 0,
    /// Clear true-colour models; missing blocks are shown by the ghost model itself (no cyan
    /// wash), while wrong block / wrong state / extra keep their distinct verifier shells.
    #[default]
    Balanced = 1,
    /// Full five-colour Litematica verifier shell, including cyan missing faces.
    Full = 2,
}

impl TintMode {
    pub fn from_u32(v: u32) -> Self {
        match v {
            0 => Self::Models,
            2 => Self::Full,
            _ => Self::Balanced,
        }
    }
}

/// Which placement guide lines are drawn in the world.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u8)]
pub enum FrameMode {
    /// No box, layer ring or origin axes.
    Off = 0,
    /// One horizontal ring on the active layer's block floor (no floating `y + 1` ring) plus
    /// short RGB origin axes. This is the phone-friendly default.
    #[default]
    Layer = 1,
    /// Full 12-edge placement box in addition to the active-layer ring and origin axes.
    Box = 2,
}

impl FrameMode {
    pub fn from_u32(v: u32) -> Self {
        match v {
            0 => Self::Off,
            2 => Self::Box,
            _ => Self::Layer,
        }
    }
}

/// Five-way Litematica verifier state used by both the model batches and the face overlays.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellVis {
    Missing,
    WrongBlock,
    WrongState,
    Extra,
    Correct,
}

/// Facts read once from live `BlockStates` handles (no strings on the hot path).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ActualFacts {
    pub loaded: bool,
    pub air: bool,
    pub replaceable: bool,
    pub exact: bool,
    pub same_block: bool,
}

/// Conservative live classification matching `session::classify_with` plus Litematica's `Extra`.
/// Same-block non-exact states start as `WrongState`; `holo::classify_live` refines only that rare
/// branch through `schem_core::verify::classify_power` so ignored/neighbour/redstone properties
/// (`waterlogged`, fence connections, stair `shape`, `lit`, ...) count as `Correct`, as Litematica.
pub fn classify_facts(want_air: bool, exact_known: bool, f: ActualFacts) -> Option<CellVis> {
    if !f.loaded {
        return (!want_air).then_some(CellVis::Missing);
    }
    if want_air {
        return (!(f.air || f.replaceable)).then_some(CellVis::Extra);
    }
    if f.exact {
        return Some(CellVis::Correct);
    }
    if f.air {
        return Some(CellVis::Missing);
    }
    if f.same_block {
        return Some(if exact_known {
            CellVis::WrongState
        } else {
            CellVis::Correct
        });
    }
    Some(if f.replaceable {
        CellVis::Missing
    } else {
        CellVis::WrongBlock
    })
}

pub fn refine_verify(status: VerifyStatus) -> CellVis {
    match status {
        VerifyStatus::Correct => CellVis::Correct,
        VerifyStatus::Missing => CellVis::Missing,
        VerifyStatus::Extra => CellVis::Extra,
        VerifyStatus::WrongBlock => CellVis::WrongBlock,
        VerifyStatus::WrongState => CellVis::WrongState,
    }
}

/// Litematica `schematicOverlayColor*` RGB defaults (alpha comes from the live sliders).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HoloColors {
    pub missing: u32,
    pub wrong_block: u32,
    pub wrong_state: u32,
    pub extra: u32,
    pub placed: u32,
}

impl Default for HoloColors {
    fn default() -> Self {
        Self {
            missing: 0x0033_B3E6,
            wrong_block: 0x00FF_3333,
            wrong_state: 0x00FF_9010,
            extra: 0x00FF_4CE6,
            placed: 0x0011_FF11,
        }
    }
}

impl HoloColors {
    pub fn rgb_for(self, vis: CellVis) -> u32 {
        let rgb = match vis {
            CellVis::Missing => self.missing,
            CellVis::WrongBlock => self.wrong_block,
            CellVis::WrongState => self.wrong_state,
            CellVis::Extra => self.extra,
            CellVis::Correct => self.placed,
        };
        rgb & 0x00FF_FFFF
    }
}

/// Pack `0xAARRGGBB` from a `0xRRGGBB` colour and a `0..=100` percentage (`30%` -> `0x4C`).
pub fn with_alpha(rgb: u32, alpha_pct: u32) -> u32 {
    let a = alpha_pct.min(100) * 255 / 100;
    (a << 24) | (rgb & 0x00FF_FFFF)
}

/// `translucent_moving_block` discards fragments below `0.10` alpha, so model opacity never drops
/// below `12%` (`31 / 255 ~= 0.122`) even if a slider or malformed value asks for less.
pub fn model_alpha_pct(pct: u32) -> u32 {
    pct.clamp(12, 95)
}

/// Litematica's `0x20` correct-block alpha against `0x4C` mismatch alpha: at the default `30%`
/// overlay opacity this reproduces `Status::Correct.overlay_argb()` (`0x2011FF11`) exactly.
pub fn placed_argb(rgb: u32, overlay_pct: u32) -> u32 {
    let base = overlay_pct.min(100) * 255 / 100;
    let a = (base * 32 / 76).clamp(10, 64);
    (a << 24) | (rgb & 0x00FF_FFFF)
}

/// Litematica / `schem_core::verify::Status::Missing` uses `0x2C` cyan against `0x4C` mismatch
/// alpha (`44 / 76`), so even `Full` verifier mode keeps missing shells lighter than real errors.
pub fn missing_argb(rgb: u32, overlay_pct: u32) -> u32 {
    let base = overlay_pct.min(100) * 255 / 100;
    let a = (base * 44 / 76).clamp(10, 88);
    (a << 24) | (rgb & 0x00FF_FFFF)
}

/// Whether `vis` emits verifier face quads under `tint` / `placed` (before opacity / loaded gates).
/// `Balanced` deliberately leaves `Missing` to the true-colour ghost model so large unbuilt walls
/// stay readable instead of turning into a solid cyan volume.
pub fn draws_status_overlay(tint: TintMode, placed: PlacedStyle, vis: CellVis) -> bool {
    match vis {
        CellVis::Missing => tint == TintMode::Full,
        CellVis::WrongBlock | CellVis::WrongState | CellVis::Extra => tint != TintMode::Models,
        CellVis::Correct => tint != TintMode::Models && placed == PlacedStyle::Faint,
    }
}

/// Verifier ARGB for one classified cell, or `None` when that status draws no face shell.
pub fn status_overlay_argb(
    tint: TintMode,
    placed: PlacedStyle,
    vis: CellVis,
    loaded: bool,
    colors: HoloColors,
    overlay_pct: u32,
) -> Option<u32> {
    if overlay_pct == 0 || !draws_status_overlay(tint, placed, vis) {
        return None;
    }
    let rgb = colors.rgb_for(vis);
    match vis {
        CellVis::Correct => loaded.then(|| placed_argb(rgb, overlay_pct)),
        CellVis::Missing => Some(missing_argb(rgb, overlay_pct)),
        CellVis::Extra | CellVis::WrongBlock | CellVis::WrongState => {
            Some(with_alpha(rgb, overlay_pct))
        }
    }
}

pub fn section_key(pos: [i32; 3]) -> [i32; 3] {
    pos.map(|c| c >> 4)
}

pub fn section_origin(sec: [i32; 3]) -> Option<[i32; 3]> {
    let wide = sec.map(|s| i64::from(s) * 16);
    Some([
        i32::try_from(wide[0]).ok()?,
        i32::try_from(wide[1]).ok()?,
        i32::try_from(wide[2]).ok()?,
    ])
}

/// Squared distance from `point` to the section's closed world box `[origin, origin + 16]`.
pub fn section_dist2(origin: [i32; 3], point: [f64; 3]) -> f64 {
    let mut sum = 0.0f64;
    for axis in 0..3 {
        let lo = f64::from(origin[axis]);
        let hi = lo + 16.0;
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

/// Mark the edited cell's section plus every adjacent section sharing a boundary face/edge/corner
/// (`1`, `2`, `4` or `8` keys): neighbour culling across a `16³` seam then refreshes too.
pub fn for_each_dirty_section(pos: [i32; 3], mut f: impl FnMut([i32; 3])) {
    let base = section_key(pos);
    let choices = |c: i32| match c & 15 {
        0 => [0, -1],
        15 => [0, 1],
        _ => [0, 0],
    };
    let xs = choices(pos[0]);
    let ys = choices(pos[1]);
    let zs = choices(pos[2]);
    for dx in xs {
        for dy in ys {
            for dz in zs {
                let next = [
                    base[0].saturating_add(dx),
                    base[1].saturating_add(dy),
                    base[2].saturating_add(dz),
                ];
                if section_origin(next).is_some() {
                    f(next);
                }
            }
        }
    }
}

/// Pack six `covered` flags into `ModelInstance::hidden_faces` (zero when inner-face culling is off).
pub fn hidden_mask(covered: [bool; 6], cull_inner: bool) -> u8 {
    if !cull_inner {
        return 0;
    }
    covered
        .into_iter()
        .enumerate()
        .fold(0u8, |mask, (bit, yes)| if yes { mask | (1 << bit) } else { mask })
}

/// Outward-nudged `1×1` face corners (`TL, BL, BR, TR` seen from outside) for `face` in `0..6`.
pub fn face_corners(pos: [i32; 3], face: usize, eps: f64) -> [[f64; 3]; 4] {
    let x = f64::from(pos[0]);
    let y = f64::from(pos[1]);
    let z = f64::from(pos[2]);
    let (x0, y0, z0) = (x - eps, y - eps, z - eps);
    let (x1, y1, z1) = (x + 1.0 + eps, y + 1.0 + eps, z + 1.0 + eps);
    match face {
        0 => [[x, y0, z + 1.0], [x, y0, z], [x + 1.0, y0, z], [x + 1.0, y0, z + 1.0]],
        1 => [[x, y1, z], [x, y1, z + 1.0], [x + 1.0, y1, z + 1.0], [x + 1.0, y1, z]],
        2 => [
            [x + 1.0, y + 1.0, z0],
            [x + 1.0, y, z0],
            [x, y, z0],
            [x, y + 1.0, z0],
        ],
        3 => [
            [x, y + 1.0, z1],
            [x, y, z1],
            [x + 1.0, y, z1],
            [x + 1.0, y + 1.0, z1],
        ],
        4 => [[x0, y + 1.0, z], [x0, y, z], [x0, y, z + 1.0], [x0, y + 1.0, z + 1.0]],
        _ => [
            [x1, y + 1.0, z + 1.0],
            [x1, y, z + 1.0],
            [x1, y, z],
            [x1, y + 1.0, z],
        ],
    }
}

/// Twelve edges of the inclusive block box `[lo, hi]` (`hi + 1` is the outer upper plane).
pub fn box_edges(lo: [i32; 3], hi: [i32; 3]) -> [([f64; 3], [f64; 3]); 12] {
    let a = lo.map(f64::from);
    let b = hi.map(|v| f64::from(v) + 1.0);
    let low = rect_ring(a[0], a[1], a[2], b[0], b[2]);
    let high = rect_ring(a[0], b[1], a[2], b[0], b[2]);
    [
        low[0],
        low[1],
        low[2],
        low[3],
        high[0],
        high[1],
        high[2],
        high[3],
        ([a[0], a[1], a[2]], [a[0], b[1], a[2]]),
        ([b[0], a[1], a[2]], [b[0], b[1], a[2]]),
        ([b[0], a[1], b[2]], [b[0], b[1], b[2]]),
        ([a[0], a[1], b[2]], [a[0], b[1], b[2]]),
    ]
}

fn rect_ring(x0: f64, y: f64, z0: f64, x1: f64, z1: f64) -> [([f64; 3], [f64; 3]); 4] {
    [
        ([x0, y, z0], [x1, y, z0]),
        ([x1, y, z0], [x1, y, z1]),
        ([x1, y, z1], [x0, y, z1]),
        ([x0, y, z1], [x0, y, z0]),
    ]
}

/// Horizontal guide rings on block-floor `Y` planes (`[lo[1], hi[1]]`, never `hi[1] + 1`).
/// `Single(y)` emits exactly one ring at `y` so the guide sits on the layer you build on instead
/// of drawing a second ring that looks like a floating extra layer.
pub fn layer_edges(lo: [i32; 3], hi: [i32; 3], mode: LayerMode) -> Vec<([f64; 3], [f64; 3])> {
    let x0 = f64::from(lo[0]);
    let z0 = f64::from(lo[2]);
    let x1 = f64::from(hi[0]) + 1.0;
    let z1 = f64::from(hi[2]) + 1.0;
    let y_min = i64::from(lo[1]);
    let y_max = i64::from(hi[1]);
    let plane = |y: i64| (y_min..=y_max).contains(&y).then(|| rect_ring(x0, y as f64, z0, x1, z1));
    match mode {
        LayerMode::All => Vec::new(),
        LayerMode::Single(y) | LayerMode::Above(y) | LayerMode::Below(y) => {
            plane(i64::from(y)).into_iter().flatten().collect()
        }
        LayerMode::Range(a, b) => {
            let low = i64::from(a.min(b));
            let high = i64::from(a.max(b));
            let second = (high != low).then_some(high).and_then(plane);
            [plane(low), second].into_iter().flatten().flatten().collect()
        }
    }
}

/// Three short coloured axis ticks starting at the placement origin block corner.
pub fn origin_axes(origin: [i32; 3]) -> [([f64; 3], [f64; 3]); 3] {
    let o = origin.map(f64::from);
    let c = [o[0] + 0.5, o[1] + 0.5, o[2] + 0.5];
    [
        (c, [c[0] + 1.75, c[1], c[2]]),
        (c, [c[0], c[1] + 1.75, c[2]]),
        (c, [c[0], c[1], c[2] + 1.75]),
    ]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndexedCell {
    pub pos: [i32; 3],
    pub slot: u32,
}

/// One-time index of a transformed `Placement` into `16³` world sections.
///
/// Overlap precedence matches `Placement::wanted_ref` exactly: walking regions in order, air never
/// erases an earlier block, a later non-air block replaces it, and a later `structure_void` clears
/// an earlier cell (`wanted_ref` filters a trailing void to `None`).
pub struct SectionPlan {
    pub palette: Vec<SchemState>,
    /// `(region, palette_index)` -> interned `palette` slot, mirroring `Session::targets`.
    pub sections: BTreeMap<[i32; 3], Vec<IndexedCell>>,
    /// Inclusive world boxes of each region, used to bound `Extra` block probes per section.
    pub regions: Vec<([i32; 3], [i32; 3])>,
    pub indexed: usize,
    pub truncated: bool,
}

impl SectionPlan {
    /// Interned palette slot for `pos` honouring multi-region / `structure_void` precedence
    /// (`None` for air, erased cells, out-of-bounds cells or cells past `MAX_INDEXED_CELLS`).
    pub fn slot_at(&self, pos: [i32; 3]) -> Option<u32> {
        let cells = self.sections.get(&section_key(pos))?;
        let idx = cells
            .binary_search_by_key(&pos, |c: &IndexedCell| c.pos)
            .ok()?;
        cells.get(idx).map(|c| c.slot)
    }

    pub fn build(placement: &Placement) -> Self {
        Self::build_with_cap(placement, MAX_INDEXED_CELLS)
    }

    pub fn build_with_cap(placement: &Placement, cap: usize) -> Self {
        let mut palette = Vec::new();
        let mut intern: BTreeMap<SchemState, u32> = BTreeMap::new();

        let mut regions = Vec::with_capacity(placement.schematic.regions.len());
        let mut grouped: BTreeMap<[i32; 3], BTreeMap<[i32; 3], u32>> = BTreeMap::new();
        let mut total_cells = 0usize;
        let mut truncated = false;
        for (ri, region) in placement.schematic.regions.iter().enumerate() {
            regions.push(region_world_box(placement, region.min, region.size));
            let pal = &placement.palettes()[ri];
            for y in 0..region.size[1] {
                for z in 0..region.size[2] {
                    for x in 0..region.size[0] {
                        let pi = region.palette_index([x, y, z]) as usize;
                        let Some(state) = pal.get(pi) else { continue };
                        if state.is_air() {
                            continue;
                        }
                        let rel = [region.min[0] + x, region.min[1] + y, region.min[2] + z];
                        let w = placement.to_world(rel);
                        let sec = section_key(w);
                        let cells = grouped.entry(sec).or_default();
                        if state.is_void() {
                            if cells.remove(&w).is_some() {
                                total_cells = total_cells.saturating_sub(1);
                            }
                            continue;
                        }
                        match cells.entry(w) {
                            Entry::Occupied(mut e) => {
                                let slot = intern_slot(&mut palette, &mut intern, state);
                                e.insert(slot);
                            }
                            Entry::Vacant(e) if total_cells < cap => {
                                let slot = intern_slot(&mut palette, &mut intern, state);
                                e.insert(slot);
                                total_cells += 1;
                            }
                            Entry::Vacant(_) => {
                                truncated = true;
                            }
                        }
                    }
                }
            }
        }
        let mut sections = BTreeMap::new();
        let mut indexed = 0usize;
        for (sec, cells) in grouped {
            indexed = indexed.saturating_add(cells.len());
            sections.insert(
                sec,
                cells
                    .into_iter()
                    .map(|(pos, slot)| IndexedCell { pos, slot })
                    .collect(),
            );
        }
        Self {
            palette,
            sections,
            regions,
            indexed,
            truncated,
        }
    }

}

fn intern_slot(
    palette: &mut Vec<SchemState>,
    intern: &mut BTreeMap<SchemState, u32>,
    state: &SchemState,
) -> u32 {
    if let Some(&slot) = intern.get(state) {
        return slot;
    }
    let slot = u32::try_from(palette.len()).unwrap_or(u32::MAX);
    palette.push(state.clone());
    intern.insert(state.clone(), slot);
    slot
}

fn region_world_box(placement: &Placement, min: [i32; 3], size: [i32; 3]) -> ([i32; 3], [i32; 3]) {
    let max = [0, 1, 2].map(|i| min[i] + size[i].saturating_sub(1));
    let mut lo = [i32::MAX; 3];
    let mut hi = [i32::MIN; 3];
    for &x in &[min[0], max[0]] {
        for &y in &[min[1], max[1]] {
            for &z in &[min[2], max[2]] {
                let w = placement.to_world([x, y, z]);
                for i in 0..3 {
                    lo[i] = lo[i].min(w[i]);
                    hi[i] = hi[i].max(w[i]);
                }
            }
        }
    }
    (lo, hi)
}

pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

pub fn encode_layer(mode: LayerMode) -> (u8, i32, i32) {
    match mode {
        LayerMode::All => (0, 0, 0),
        LayerMode::Single(y) => (1, y, y),
        LayerMode::Above(y) => (2, y, y),
        LayerMode::Below(y) => (3, y, y),
        LayerMode::Range(a, b) => (4, a.min(b), a.max(b)),
    }
}

pub fn decode_layer(kind: u8, a: i32, b: i32) -> LayerMode {
    match kind {
        1 => LayerMode::Single(a),
        2 => LayerMode::Above(a),
        3 => LayerMode::Below(a),
        4 => LayerMode::Range(a.min(b), a.max(b)),
        _ => LayerMode::All,
    }
}

pub const MAX_DIMENSION_LEN: usize = 128;
/// Maximum block edits coalesced into one personal sync flush (older ones degrade to section marks).
pub const MAX_DIRTY_POSITIONS: usize = 48;
/// Maximum chunk columns coalesced into one personal sync flush.
pub const MAX_DIRTY_CHUNKS: usize = 12;

/// Per-tick main-thread work limit for client section extraction (never scales with schematic size).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TickBudget {
    pub reads_left: usize,
    pub detailed_left: usize,
    pub sections_left: usize,
}

impl Default for TickBudget {
    fn default() -> Self {
        Self {
            reads_left: 4_096,
            detailed_left: 512,
            sections_left: 4,
        }
    }
}

impl TickBudget {
    pub fn can_start_section(&self) -> bool {
        self.sections_left > 0 && self.reads_left > 0 && self.detailed_left > 0
    }

    pub fn finish_section(&mut self) {
        self.sections_left = self.sections_left.saturating_sub(1);
    }

    /// Cheap `block_state` array read (air included).
    pub fn take_read(&mut self) -> bool {
        if self.reads_left == 0 {
            return false;
        }
        self.reads_left -= 1;
        true
    }

    /// Full state compare / model instance / string parse on a non-air cell.
    pub fn take_detail(&mut self) -> bool {
        if self.detailed_left == 0 {
            return false;
        }
        self.detailed_left -= 1;
        true
    }
}

/// Per-frame submission ceiling: nearest cached sections claim copies and quads first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DrawBudget {
    pub models_left: usize,
    pub quads_left: usize,
    pub models_taken: usize,
    pub quads_taken: usize,
    pub truncated: bool,
}

impl DrawBudget {
    pub fn new(max_models: usize, max_quads: usize) -> Self {
        Self {
            models_left: max_models,
            quads_left: max_quads,
            ..Self::default()
        }
    }

    pub fn take_models(&mut self, want: usize) -> usize {
        let n = want.min(self.models_left);
        if n < want {
            self.truncated = true;
        }
        self.models_left -= n;
        self.models_taken += n;
        n
    }

    pub fn take_quads(&mut self, want: usize) -> usize {
        let n = want.min(self.quads_left);
        if n < want {
            self.truncated = true;
        }
        self.quads_left -= n;
        self.quads_taken += n;
        n
    }
}

/// Interior model-face culling is sound only between two non-BER full occluding cubes.
pub fn cull_pair(self_opaque: bool, neighbor_opaque: bool, cull_inner: bool) -> bool {
    cull_inner && self_opaque && neighbor_opaque
}

/// Status-aware shell culling: two adjacent cells with the *same verifier status* share an
/// interior tint colour even when they use different blocks (e.g. stone beside deepslate), so
/// skipping that shared face removes double-sided translucent accumulation without extra reads.
pub fn tint_shell_faces(
    neighbor_vis: [Option<CellVis>; 6],
    own: CellVis,
    draw: bool,
) -> [bool; 6] {
    if !draw {
        return [false; 6];
    }
    neighbor_vis.map(|n| n != Some(own))
}

pub fn parse_holo_mode_arg(raw: &str) -> Option<Option<HoloMode>> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "layer" | "layers" | "single" | "range" | "0" => Some(Some(HoloMode::Layer)),
        "all" | "1" => Some(Some(HoloMode::All)),
        "off" | "none" | "hide" | "2" => Some(Some(HoloMode::Off)),
        "default" | "auto" | "reset" => Some(None),
        _ => None,
    }
}

pub fn next_holo_mode(mode: HoloMode) -> HoloMode {
    match mode {
        HoloMode::Layer => HoloMode::All,
        HoloMode::All => HoloMode::Off,
        HoloMode::Off => HoloMode::Layer,
    }
}

pub fn parse_tint_arg(raw: &str) -> Option<Option<TintMode>> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "models" | "model" | "ghost" | "ghosts" | "clear" | "0" => Some(Some(TintMode::Models)),
        "balanced" | "balance" | "subtle" | "1" => Some(Some(TintMode::Balanced)),
        "full" | "verifier" | "all" | "2" => Some(Some(TintMode::Full)),
        "default" | "auto" | "reset" => Some(None),
        _ => None,
    }
}

pub fn next_tint_mode(mode: TintMode) -> TintMode {
    match mode {
        TintMode::Models => TintMode::Balanced,
        TintMode::Balanced => TintMode::Full,
        TintMode::Full => TintMode::Models,
    }
}

pub fn parse_frame_arg(raw: &str) -> Option<Option<FrameMode>> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "off" | "none" | "hide" | "false" | "0" => Some(Some(FrameMode::Off)),
        "layer" | "ring" | "current" | "1" => Some(Some(FrameMode::Layer)),
        "box" | "all" | "full" | "on" | "true" | "2" => Some(Some(FrameMode::Box)),
        "default" | "auto" | "reset" => Some(None),
        _ => None,
    }
}

pub fn next_frame_mode(mode: FrameMode) -> FrameMode {
    match mode {
        FrameMode::Off => FrameMode::Layer,
        FrameMode::Layer => FrameMode::Box,
        FrameMode::Box => FrameMode::Off,
    }
}

pub fn parse_placed_arg(raw: &str) -> Option<Option<PlacedStyle>> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "faint" | "show" | "on" | "green" | "0" => Some(Some(PlacedStyle::Faint)),
        "hidden" | "hide" | "off" | "1" => Some(Some(PlacedStyle::Hidden)),
        "default" | "auto" | "reset" => Some(None),
        _ => None,
    }
}

pub fn parse_toggle_arg(raw: &str) -> Option<Option<bool>> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "on" | "true" | "yes" | "1" => Some(Some(true)),
        "off" | "false" | "no" | "0" => Some(Some(false)),
        "default" | "auto" | "reset" => Some(None),
        _ => None,
    }
}

pub fn step_override(current: Option<u32>, default: u32, delta: i32, lo: u32, hi: u32) -> u32 {
    let base = current.unwrap_or(default);
    (i64::from(base) + i64::from(delta)).clamp(i64::from(lo), i64::from(hi)) as u32
}

/// Personal server -> client hologram snapshot (registered `.optional()` as `schem_planner:holo`).
/// Carries only bounded primitives and owned `String`s: the client reads the matching file from
/// its own `config/schematics/` once per `same_geometry` change and never sends world packets.
#[derive(Clone, Debug, PartialEq, Eq, mod_api::Wire)]
pub struct HoloSync {
    pub active: bool,
    pub file_name: String,
    pub dimension: String,
    pub source_hash: u64,
    /// Server-assigned load generation: distinguishes re-loading the same file at the same spot.
    pub load_id: u32,
    pub origin: [i32; 3],
    pub rotation: u8,
    pub mirror: u8,
    pub layer_kind: u8,
    pub layer_a: i32,
    pub layer_b: i32,
    pub holo_mode: u8,
    pub placed_mode: u8,
    /// [`TintMode`] discriminant resolved on the server (`0` models, `1` balanced, `2` full).
    pub tint_mode: u8,
    /// [`FrameMode`] discriminant resolved on the server (`0` off, `1` layer ring, `2` full box).
    pub frame_mode: u8,
    /// Server-resolved per-player Easy Place state (`/schem easy`, default ON since v0.3.6).
    pub easy_on: bool,
    /// Server `easy_place_hold` setting (default ON): hold Use keeps placing every vanilla repeat.
    pub easy_hold: bool,
    /// Easy Place may lean a block on any neighbour when nothing is under it.
    pub easy_floating: bool,
    /// Configured reach in tenths (`20..=50`; `0` in a cleared snapshot means the 4.5 default).
    pub easy_reach: u8,
    /// Current build/tracked layer `Y`, used for the single ring when `layer_kind` is `All`.
    pub focus_y: i32,
    /// `0` follows the Options slider; `12..=95` is a per-session ghost opacity percentage.
    pub alpha_override: u8,
    /// `0` follows the Options slider; `16..=256` is a per-session horizontal/spherical radius.
    pub radius_override: u16,
    pub refresh: u32,
    /// Rebuild all cached sections without re-reading the schematic file.
    pub full: bool,
    pub dirty: Vec<[i32; 3]>,
    pub chunks: Vec<[i32; 2]>,
}

impl HoloSync {
    pub fn cleared(dimension: String, refresh: u32) -> Self {
        Self {
            active: false,
            file_name: String::new(),
            dimension,
            source_hash: 0,
            load_id: 0,
            origin: [0; 3],
            rotation: 0,
            mirror: 0,
            layer_kind: 0,
            layer_a: 0,
            layer_b: 0,
            holo_mode: HoloMode::Off as u8,
            placed_mode: PlacedStyle::Hidden as u8,
            tint_mode: TintMode::Balanced as u8,
            frame_mode: FrameMode::Off as u8,
            easy_on: false,
            easy_floating: false,
            easy_hold: true,
            easy_floating: false,
            easy_reach: 0,
            focus_y: 0,
            alpha_override: 0,
            radius_override: 0,
            refresh,
            full: false,
            dirty: Vec::new(),
            chunks: Vec::new(),
        }
    }

    pub fn valid(&self) -> bool {
        if self.dimension.len() > MAX_DIMENSION_LEN
            || (!self.dimension.is_empty() && !self.dimension.bytes().all(|b| b.is_ascii_graphic()))
        {
            return false;
        }
        if self.rotation >= 4
            || self.mirror > 2
            || self.layer_kind > 4
            || self.holo_mode > 2
            || self.placed_mode > 1
            || self.tint_mode > 2
            || self.frame_mode > 2
            || (self.easy_reach != 0
                && !(crate::auto_core::MIN_REACH_TENTHS as u8..=crate::auto_core::MAX_REACH_TENTHS as u8)
                    .contains(&self.easy_reach))
            || (self.alpha_override != 0 && !(12..=95).contains(&self.alpha_override))
            || (self.radius_override != 0 && !(16..=256).contains(&self.radius_override))
            || self.dirty.len() > MAX_DIRTY_POSITIONS
            || self.chunks.len() > MAX_DIRTY_CHUNKS
        {
            return false;
        }
        if !self.active {
            return self.file_name.len() <= 255;
        }
        !self.dimension.is_empty()
            && self.file_name.len() <= 255
            && !self.file_name.contains(['/', '\\'])
            && plan::check_file_query(&self.file_name).is_ok()
    }

    /// True when only layer / display toggles / refresh changed, not file, hash or transform.
    pub fn same_geometry(&self, other: &Self) -> bool {
        self.active == other.active
            && self.file_name == other.file_name
            && self.dimension == other.dimension
            && self.source_hash == other.source_hash
            && self.load_id == other.load_id
            && self.origin == other.origin
            && self.rotation == other.rotation
            && self.mirror == other.mirror
    }

    pub fn layer(&self) -> LayerMode {
        decode_layer(self.layer_kind, self.layer_a, self.layer_b)
    }

    /// Whether Easy Place may set a block that has nothing under it.
    pub fn easy_floating(&self) -> bool {
        self.easy_floating
    }

    pub fn easy_reach_tenths(&self) -> u32 {
        if self.easy_reach == 0 {
            crate::auto_core::DEFAULT_REACH_TENTHS
        } else {
            u32::from(self.easy_reach)
        }
    }

    pub fn mode(&self) -> HoloMode {
        if self.active {
            HoloMode::from_u32(u32::from(self.holo_mode))
        } else {
            HoloMode::Off
        }
    }

    pub fn placed(&self) -> PlacedStyle {
        PlacedStyle::from_u32(u32::from(self.placed_mode))
    }

    pub fn tint(&self) -> TintMode {
        TintMode::from_u32(u32::from(self.tint_mode))
    }

    pub fn frame(&self) -> FrameMode {
        if self.active {
            FrameMode::from_u32(u32::from(self.frame_mode))
        } else {
            FrameMode::Off
        }
    }

    /// Layer used by the single guide ring: in `All` mode this follows `focus_y` so the player
    /// still gets one current-layer ring without enabling the full multi-storey box.
    pub fn guide_layer(&self) -> LayerMode {
        match self.layer() {
            LayerMode::All => LayerMode::Single(self.focus_y),
            other => other,
        }
    }

    pub fn transform(&self) -> (Rotation, Mirror) {
        let mirror = match self.mirror {
            1 => Mirror::LeftRight,
            2 => Mirror::FrontBack,
            _ => Mirror::None,
        };
        (Rotation::from_quarter_turns(self.rotation), mirror)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use schem_core::schematic::{Metadata, Region, Schematic};

    #[test]
    fn litematica_default_colours_and_alpha_ratios() {
        let c = HoloColors::default();
        assert_eq!(c.rgb_for(CellVis::Missing), 0x33B3E6);
        assert_eq!(c.rgb_for(CellVis::WrongBlock), 0xFF3333);
        assert_eq!(c.rgb_for(CellVis::WrongState), 0xFF9010);
        assert_eq!(c.rgb_for(CellVis::Extra), 0xFF4CE6);
        assert_eq!(c.rgb_for(CellVis::Correct), 0x11FF11);
        // 30% reference overlay reproduces Litematica's mismatch & correct ARGB values exactly.
        assert_eq!(with_alpha(c.wrong_block, 30), VerifyStatus::WrongBlock.overlay_argb());
        assert_eq!(with_alpha(c.extra, 30), VerifyStatus::Extra.overlay_argb());
        assert_eq!(missing_argb(c.missing, 30), VerifyStatus::Missing.overlay_argb());
        assert_eq!(placed_argb(c.placed, 30), VerifyStatus::Correct.overlay_argb());
        assert_eq!(placed_argb(c.placed, 0) >> 24, 10);
        assert_eq!(placed_argb(c.placed, 100) >> 24, 64);
        assert_eq!(with_alpha(0xFFFF_FFFF, 100), 0xFFFF_FFFF);
        assert_eq!(with_alpha(0xAA33_B3E6, 0), 0x0033_B3E6);
        // Model alpha stays strictly above the translucent moving-block 0.10 discard floor.
        assert!(f64::from(with_alpha(0xFF_FFFF, model_alpha_pct(0)) >> 24) / 255.0 > 0.10);
        assert_eq!(model_alpha_pct(100), 95);
    }

    #[test]
    fn section_keys_and_origins_handle_negative_and_extreme_coords() {
        assert_eq!(section_key([0, 15, 16]), [0, 0, 1]);
        assert_eq!(section_key([-1, -16, -17]), [-1, -1, -2]);
        assert_eq!(section_origin([-1, -4, 2]), Some([-16, -64, 32]));
        assert_eq!(section_origin([i32::MAX, 0, 0]), None);
        assert_eq!(section_dist2([0, 0, 0], [4.0, 20.0, -2.0]), 16.0 + 4.0);
        assert_eq!(section_dist2([0, 0, 0], [8.0, 8.0, 8.0]), 0.0);
    }

    #[test]
    fn boundary_edits_mark_one_two_four_or_eight_sections() {
        let collect = |p: [i32; 3]| {
            let mut v = Vec::new();
            for_each_dirty_section(p, |k| v.push(k));
            v.sort();
            v.dedup();
            v
        };
        assert_eq!(collect([5, 70, -5]), vec![[0, 4, -1]]);
        assert_eq!(collect([16, 70, -5]), vec![[0, 4, -1], [1, 4, -1]]);
        assert_eq!(
            collect([15, 70, 0]).len(),
            4,
            "block on +x/+z edge inside its Y section touches four sections"
        );
        assert_eq!(collect([15, 64, 0]).len(), 8, "x=15, y=64 and z=0 are all seam coords");
        let corner = collect([-16, 79, -1]);
        assert_eq!(corner.len(), 8);
        assert!(corner.contains(&[-2, 4, -1]));
        assert!(corner.contains(&[-1, 5, -1]));
    }

    #[test]
    fn hidden_mask_bits_follow_down_up_north_south_west_east() {
        assert_eq!(hidden_mask([true; 6], false), 0);
        assert_eq!(hidden_mask([true; 6], true), 0b11_1111);
        assert_eq!(
            hidden_mask([true, false, true, false, true, false], true),
            0b01_0101
        );
        assert_eq!(hidden_mask([false, true, false, true, false, true], true), 0b10_1010);
    }

    #[test]
    fn face_corners_sit_outside_each_block_plane() {
        let p = [-3, 64, 9];
        let eps = OVERLAY_EPS;
        let quads: Vec<_> = (0..6).map(|f| face_corners(p, f, eps)).collect();
        for c in &quads[0] {
            assert!((c[1] - (64.0 - eps)).abs() < 1e-9);
        }
        for c in &quads[1] {
            assert!((c[1] - (65.0 + eps)).abs() < 1e-9);
        }
        for c in &quads[2] {
            assert!((c[2] - (9.0 - eps)).abs() < 1e-9);
        }
        for c in &quads[3] {
            assert!((c[2] - (10.0 + eps)).abs() < 1e-9);
        }
        for c in &quads[4] {
            assert!((c[0] - (-3.0 - eps)).abs() < 1e-9);
        }
        for c in &quads[5] {
            assert!((c[0] - (-2.0 + eps)).abs() < 1e-9);
        }
        for q in &quads {
            assert!(q.iter().flatten().all(|v| v.is_finite()));
        }
        assert!(face_corners([i32::MIN, i32::MAX, 0], 1, eps)
            .iter()
            .flatten()
            .all(|v| v.is_finite()));
    }

    #[test]
    fn box_layer_and_origin_guides_match_world_planes() {
        let edges = box_edges([10, 64, -2], [12, 65, 0]);
        assert_eq!(edges.len(), 12);
        assert!(edges.iter().any(|&(a, b)| a == [10.0, 66.0, -2.0] && b == [13.0, 66.0, -2.0]));
        assert!(layer_edges([10, 64, -2], [12, 65, 0], LayerMode::All).is_empty());
        let single = layer_edges([10, 64, -2], [12, 70, 0], LayerMode::Single(65));
        assert_eq!(single.len(), 4, "one ring only: no floating y+1 ring");
        assert!(single.iter().all(|&(a, b)| a[1] == 65.0 && b[1] == 65.0));
        let top = layer_edges([10, 64, -2], [12, 70, 0], LayerMode::Single(70));
        assert_eq!(top.len(), 4);
        assert!(top.iter().all(|&(a, b)| a[1] == 70.0 && b[1] == 70.0));
        assert!(layer_edges([10, 64, -2], [12, 70, 0], LayerMode::Single(71)).is_empty());
        let range = layer_edges([10, 64, -2], [12, 70, 0], LayerMode::Range(68, 65));
        assert_eq!(range.len(), 8);
        assert!(range.iter().all(|&(a, b)| a[1] == b[1] && (a[1] == 65.0 || a[1] == 68.0)));
        assert_eq!(
            layer_edges([10, 64, -2], [12, 70, 0], LayerMode::Range(66, 66)).len(),
            4
        );
        assert_eq!(layer_edges([10, 64, -2], [12, 70, 0], LayerMode::Above(99)).len(), 0);
        let below = layer_edges([10, 64, -2], [12, 70, 0], LayerMode::Below(65));
        assert_eq!(below.len(), 4);
        assert!(below.iter().all(|&(a, b)| a[1] == 65.0 && b[1] == 65.0));
        let axes = origin_axes([0, 64, 0]);
        assert_eq!(axes[0].0, [0.5, 64.5, 0.5]);
        assert_eq!(axes[1].1, [0.5, 66.25, 0.5]);
    }

    #[test]
    fn classification_truth_table_matches_verifier_rules() {
        let air = ActualFacts { loaded: true, air: true, replaceable: true, exact: false, same_block: false };
        let grass = ActualFacts { loaded: true, air: false, replaceable: true, exact: false, same_block: false };
        let stone = ActualFacts { loaded: true, air: false, replaceable: false, exact: false, same_block: false };
        let exact = ActualFacts { exact: true, same_block: true, ..stone };
        let turned = ActualFacts { same_block: true, ..stone };
        let unloaded = ActualFacts::default();

        assert_eq!(classify_facts(false, true, exact), Some(CellVis::Correct));
        assert_eq!(classify_facts(false, true, air), Some(CellVis::Missing));
        assert_eq!(classify_facts(false, true, grass), Some(CellVis::Missing));
        assert_eq!(classify_facts(false, true, stone), Some(CellVis::WrongBlock));
        assert_eq!(classify_facts(false, true, turned), Some(CellVis::WrongState));
        assert_eq!(classify_facts(false, false, turned), Some(CellVis::Correct));
        assert_eq!(classify_facts(true, true, air), None);
        assert_eq!(classify_facts(true, true, grass), None);
        assert_eq!(classify_facts(true, true, stone), Some(CellVis::Extra));
        assert_eq!(classify_facts(false, true, unloaded), Some(CellVis::Missing));
        assert_eq!(classify_facts(true, true, unloaded), None);
        assert_eq!(refine_verify(VerifyStatus::Correct), CellVis::Correct);
        assert_eq!(refine_verify(VerifyStatus::WrongState), CellVis::WrongState);
    }

    fn overlap_placement() -> Placement {
        let first = Region::from_fn("a", [0, 0, 0], [3, 1, 1], |[x, _, _]| match x {
            0 => SchemState::new("minecraft:stone", &[]),
            1 => SchemState::new("minecraft:dirt", &[]),
            _ => SchemState::new("minecraft:glass", &[]),
        });
        // Region b: air at 0 (keeps stone), bricks at 1 (wins over dirt), void at 2 (clears glass).
        let second = Region::from_fn("b", [0, 0, 0], [3, 1, 1], |[x, _, _]| match x {
            0 => SchemState::air(),
            1 => SchemState::new("minecraft:bricks", &[]),
            _ => SchemState::new("minecraft:structure_void", &[]),
        });
        let schem = Schematic {
            version: 7,
            data_version: 4671,
            metadata: Metadata::default(),
            regions: vec![first, second],
        };
        Placement::new("overlap.litematic".into(), schem, [16, 64, -16]).unwrap()
    }

    #[test]
    fn section_plan_matches_wanted_ref_overlap_and_void_precedence() {
        let p = overlap_placement();
        let plan = SectionPlan::build(&p);
        assert!(!plan.truncated);
        assert_eq!(plan.indexed, 2);
        let cells = &plan.sections[&[1, 4, -1]];
        let at = |x: i32| cells.iter().find(|c| c.pos == [x, 64, -16]).map(|c| plan.palette[c.slot as usize].name.as_str());
        assert_eq!(at(16), Some("minecraft:stone"));
        assert_eq!(at(17), Some("minecraft:bricks"));
        assert_eq!(at(18), None);
        // `slot_at` resolves through the interned palette (never `(region, palette_index)`):
        // overwritten cells return the winning region's slot and voided / out-of-bounds cells `None`.
        for (x, name) in [(16, Some("minecraft:stone")), (17, Some("minecraft:bricks")), (18, None), (19, None)] {
            let got = plan
                .slot_at([x, 64, -16])
                .and_then(|s| plan.palette.get(s as usize))
                .map(|st| st.name.as_str());
            assert_eq!(got, name, "slot_at x={x}");
        }
        let capped = SectionPlan::build_with_cap(&p, 1);
        assert_eq!(capped.slot_at([17, 64, -16]), None, "cells past cap stay unindexed");
        // Every non-air `wanted_ref` in the box agrees with the section index.
        for x in 16..=18 {
            if let Some(r) = p.wanted_ref([x, 64, -16]).filter(|&r| !p.palette_state(r).is_air()) {
                assert_eq!(at(x), Some(p.palette_state(r).name.as_str()));
            }
        }
        assert_eq!(plan.regions.len(), 2);
        assert_eq!(plan.regions[0], ([16, 64, -16], [18, 64, -16]));
        assert!(plan.palette.iter().all(|st| !st.is_air() && !st.is_void()));
    }

    #[test]
    fn section_plan_cap_is_deterministic_and_keeps_existing_overwrites() {
        let p = overlap_placement();
        let one = SectionPlan::build_with_cap(&p, 1);
        assert!(one.truncated);
        assert_eq!(one.indexed, 1);
        let two = SectionPlan::build_with_cap(&p, 2);
        assert!(two.truncated, "third cell of region a exceeded cap 2 before region b voided it");
        assert_eq!(two.indexed, 2);
        let three = SectionPlan::build_with_cap(&p, 3);
        assert!(!three.truncated);
        assert_eq!(three.indexed, 2);
        let zero = SectionPlan::build_with_cap(&p, 0);
        assert!(zero.truncated);
        assert_eq!(zero.indexed, 0);
    }

    #[test]
    fn layer_codec_and_sync_validation_are_total_and_bounded() {
        for mode in [
            LayerMode::All,
            LayerMode::Single(-64),
            LayerMode::Above(120),
            LayerMode::Below(-10),
            LayerMode::Range(70, 64),
        ] {
            let (k, a, b) = encode_layer(mode);
            let back = decode_layer(k, a, b);
            let expected = match mode {
                LayerMode::Range(lo, hi) => LayerMode::Range(lo.min(hi), lo.max(hi)),
                other => other,
            };
            assert_eq!(back, expected);
        }
        assert_eq!(decode_layer(99, 1, 2), LayerMode::All);
        let mut msg = HoloSync {
            active: true,
            file_name: "mansin.litematic".into(),
            dimension: "minecraft:overworld".into(),
            source_hash: 42,
            load_id: 7,
            origin: [10, 64, -4],
            rotation: 1,
            mirror: 2,
            layer_kind: 1,
            layer_a: 64,
            layer_b: 64,
            holo_mode: 0,
            placed_mode: 0,
            tint_mode: 1,
            frame_mode: 2,
            easy_on: false,
            easy_hold: true,
            easy_reach: 45,
            focus_y: 64,
            alpha_override: 0,
            radius_override: 0,
            refresh: 3,
            full: false,
            dirty: vec![[11, 64, -4]],
            chunks: vec![[0, -1]],
        };
        assert!(msg.valid());
        assert_eq!(msg.transform(), (Rotation::Clockwise90, Mirror::FrontBack));
        assert_eq!(msg.layer(), LayerMode::Single(64));
        assert_eq!(msg.mode(), HoloMode::Layer);
        assert!(msg.mode().contains(msg.layer(), 64));
        assert!(!msg.mode().contains(msg.layer(), 65));
        assert!(HoloMode::All.section_intersects(msg.layer(), [0, 0, 0]));
        assert!(HoloMode::Layer.section_intersects(LayerMode::Single(79), [0, 64, 0]));
        assert!(!HoloMode::Layer.section_intersects(LayerMode::Single(80), [0, 64, 0]));
        assert!(!HoloMode::Off.section_intersects(LayerMode::All, [0, 64, 0]));

        let mut display = msg.clone();
        display.layer_kind = 4;
        display.layer_a = 64;
        display.layer_b = 68;
        display.holo_mode = 1;
        display.placed_mode = 1;
        display.frame_mode = 1;
        display.tint_mode = 2;
        display.focus_y = 66;
        display.refresh = 4;
        display.alpha_override = 60;
        display.radius_override = 128;
        display.full = true;
        display.dirty.clear();
        assert!(msg.same_geometry(&display));
        display.origin[0] += 1;
        assert!(!msg.same_geometry(&display));

        for bad in ["../x.litematic", "a/b.litematic", ".hidden.litematic", "a:b.litematic"] {
            msg.file_name = bad.into();
            assert!(!msg.valid(), "{bad}");
        }
        msg.file_name = "ok.litematic".into();
        msg.rotation = 4;
        assert!(!msg.valid());
        msg.rotation = 0;
        msg.dimension = "bad dim".into();
        assert!(!msg.valid());
        let clear = HoloSync::cleared("minecraft:overworld".into(), 9);
        assert!(clear.valid());
        assert_eq!(clear.mode(), HoloMode::Off);
        assert!(!clear.same_geometry(&HoloSync::cleared("minecraft:the_nether".into(), 9)));
    }

    #[test]
    fn tick_and_draw_budgets_never_exceed_caps_and_flag_truncation() {
        let mut tick = TickBudget::default();
        assert!(tick.can_start_section());
        for _ in 0..512 {
            assert!(tick.take_detail());
        }
        assert!(!tick.take_detail());
        assert!(!tick.can_start_section());
        assert_eq!(tick.reads_left, 4_096);
        tick.finish_section();
        assert_eq!(tick.sections_left, 3);

        let mut draw = DrawBudget::new(10, 7);
        assert!(!draw.truncated);
        assert_eq!(draw.take_models(4), 4);
        assert_eq!(draw.take_quads(7), 7);
        assert!(!draw.truncated);
        assert_eq!(draw.take_models(8), 6);
        assert!(draw.truncated);
        assert_eq!(draw.models_taken, 10);
        assert_eq!(draw.models_left, 0);
        assert_eq!(draw.take_models(1), 0);
        assert_eq!(draw.take_quads(1), 0);
        assert_eq!(draw.quads_taken, 7);
    }

    #[test]
    fn culling_and_shell_faces_keep_non_cubes_and_layer_edges_visible() {
        assert!(cull_pair(true, true, true));
        assert!(!cull_pair(true, false, true), "glass/leaves/slab neighbour");
        assert!(!cull_pair(false, true, true), "slab/stair self");
        assert!(!cull_pair(true, true, false), "user disabled inner culling");
        // Different palette slots with the same status still share one interior tint boundary.
        assert_eq!(
            tint_shell_faces([Some(CellVis::Missing); 6], CellVis::Missing, true),
            [false; 6]
        );
        let mut mixed = [Some(CellVis::Missing); 6];
        mixed[0] = Some(CellVis::WrongBlock); // different status below: bottom face drawn
        mixed[1] = None; // outside active layer above: top face drawn
        assert_eq!(
            tint_shell_faces(mixed, CellVis::Missing, true),
            [true, true, false, false, false, false]
        );
        assert_eq!(
            tint_shell_faces(mixed, CellVis::Missing, false),
            [false; 6]
        );
    }

    #[test]
    fn tint_modes_separate_clear_models_from_verifier_shells() {
        let c = HoloColors::default();
        for vis in [
            CellVis::Missing,
            CellVis::WrongBlock,
            CellVis::WrongState,
            CellVis::Extra,
            CellVis::Correct,
        ] {
            assert_eq!(
                status_overlay_argb(TintMode::Models, PlacedStyle::Faint, vis, true, c, 35),
                None
            );
        }
        // Balanced: no cyan wash on missing ghosts, but every actionable mismatch stays distinct.
        assert_eq!(
            status_overlay_argb(TintMode::Balanced, PlacedStyle::Faint, CellVis::Missing, true, c, 35),
            None
        );
        let wrong = status_overlay_argb(TintMode::Balanced, PlacedStyle::Hidden, CellVis::WrongBlock, true, c, 35);
        let state = status_overlay_argb(TintMode::Balanced, PlacedStyle::Hidden, CellVis::WrongState, true, c, 35);
        let extra = status_overlay_argb(TintMode::Balanced, PlacedStyle::Hidden, CellVis::Extra, true, c, 35);
        assert!(wrong.is_some() && state.is_some() && extra.is_some());
        assert_ne!(wrong, state);
        assert_ne!(wrong, extra);
        assert_ne!(state, extra);
        assert_eq!(
            status_overlay_argb(TintMode::Balanced, PlacedStyle::Hidden, CellVis::Correct, true, c, 35),
            None
        );
        let placed = status_overlay_argb(TintMode::Balanced, PlacedStyle::Faint, CellVis::Correct, true, c, 30)
            .expect("faint placed shell");
        assert_eq!(placed, VerifyStatus::Correct.overlay_argb());
        assert_ne!(Some(placed), wrong);
        assert_eq!(
            status_overlay_argb(TintMode::Balanced, PlacedStyle::Faint, CellVis::Correct, false, c, 30),
            None,
            "unloaded chunks never tint as placed"
        );
        // Full restores Litematica's five-colour shell including missing cyan.
        assert_eq!(
            status_overlay_argb(TintMode::Full, PlacedStyle::Hidden, CellVis::Missing, false, c, 30),
            Some(VerifyStatus::Missing.overlay_argb())
        );
        assert_eq!(
            status_overlay_argb(TintMode::Full, PlacedStyle::Faint, CellVis::WrongBlock, true, c, 0),
            None
        );
    }

    #[test]
    fn tint_and_frame_parsers_cycles_and_sync_bounds_are_total() {
        assert_eq!(parse_tint_arg("models"), Some(Some(TintMode::Models)));
        assert_eq!(parse_tint_arg("Balanced"), Some(Some(TintMode::Balanced)));
        assert_eq!(parse_tint_arg("verifier"), Some(Some(TintMode::Full)));
        assert_eq!(parse_tint_arg("reset"), Some(None));
        assert_eq!(parse_tint_arg("blue"), None);
        assert_eq!(next_tint_mode(TintMode::Models), TintMode::Balanced);
        assert_eq!(next_tint_mode(TintMode::Balanced), TintMode::Full);
        assert_eq!(next_tint_mode(TintMode::Full), TintMode::Models);
        assert_eq!(TintMode::from_u32(99), TintMode::Balanced);

        assert_eq!(parse_frame_arg("off"), Some(Some(FrameMode::Off)));
        assert_eq!(parse_frame_arg("layer"), Some(Some(FrameMode::Layer)));
        assert_eq!(parse_frame_arg("on"), Some(Some(FrameMode::Box)));
        assert_eq!(parse_frame_arg("default"), Some(None));
        assert_eq!(parse_frame_arg("tall"), None);
        assert_eq!(next_frame_mode(FrameMode::Off), FrameMode::Layer);
        assert_eq!(next_frame_mode(FrameMode::Layer), FrameMode::Box);
        assert_eq!(next_frame_mode(FrameMode::Box), FrameMode::Off);

        let mut msg = HoloSync::cleared("minecraft:overworld".into(), 1);
        msg.active = true;
        msg.file_name = "ok.litematic".into();
        msg.layer_kind = 0;
        msg.focus_y = -60;
        assert_eq!(msg.guide_layer(), LayerMode::Single(-60));
        msg.tint_mode = 3;
        assert!(!msg.valid());
        msg.tint_mode = 2;
        msg.frame_mode = 3;
        assert!(!msg.valid());
        msg.frame_mode = 1;
        assert!(msg.valid());
        assert_eq!(msg.frame(), FrameMode::Layer);
        assert_eq!(HoloSync::cleared("minecraft:overworld".into(), 1).frame(), FrameMode::Off);
    }

    #[test]
    fn holo_argument_parsers_and_override_steps_are_total() {
        assert_eq!(parse_holo_mode_arg("all"), Some(Some(HoloMode::All)));
        assert_eq!(parse_holo_mode_arg("OFF"), Some(Some(HoloMode::Off)));
        assert_eq!(parse_holo_mode_arg("reset"), Some(None));
        assert_eq!(parse_holo_mode_arg("giant"), None);
        assert_eq!(next_holo_mode(HoloMode::Layer), HoloMode::All);
        assert_eq!(next_holo_mode(HoloMode::All), HoloMode::Off);
        assert_eq!(next_holo_mode(HoloMode::Off), HoloMode::Layer);
        assert_eq!(parse_placed_arg("hidden"), Some(Some(PlacedStyle::Hidden)));
        assert_eq!(parse_placed_arg("faint"), Some(Some(PlacedStyle::Faint)));
        assert_eq!(parse_placed_arg("maybe"), None);
        assert_eq!(parse_toggle_arg("on"), Some(Some(true)));
        assert_eq!(parse_toggle_arg("0"), Some(Some(false)));
        assert_eq!(parse_toggle_arg("default"), Some(None));
        assert_eq!(parse_toggle_arg("side"), None);
        assert_eq!(step_override(None, 45, 10, 12, 95), 55);
        assert_eq!(step_override(Some(90), 45, 10, 12, 95), 95);
        assert_eq!(step_override(Some(12), 45, -10, 12, 95), 12);
        assert_eq!(step_override(Some(i32::MAX as u32), 45, -10, 12, 95), 95);
    }

    #[test]
    fn sync_rejects_oversized_dirty_lists_and_bad_overrides() {
        let mut msg = HoloSync::cleared("minecraft:overworld".into(), 1);
        msg.alpha_override = 5;
        assert!(!msg.valid());
        msg.alpha_override = 12;
        assert!(msg.valid());
        msg.alpha_override = 96;
        assert!(!msg.valid());
        msg.alpha_override = 0;
        msg.radius_override = 8;
        assert!(!msg.valid());
        msg.radius_override = 0;
        msg.dirty = vec![[0, 64, 0]; MAX_DIRTY_POSITIONS + 1];
        assert!(!msg.valid());
        msg.dirty = vec![[0, 64, 0]; MAX_DIRTY_POSITIONS];
        assert!(msg.valid());
        msg.chunks = vec![[0, 0]; MAX_DIRTY_CHUNKS + 1];
        assert!(!msg.valid());
    }

    #[test]
    fn fnv1a64_matches_standard_vectors() {
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a64(b"foobar"), 0x8594_4171_f739_67e8);
    }
}

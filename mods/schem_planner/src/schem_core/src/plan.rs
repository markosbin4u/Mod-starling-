//! Game-independent build-plan cache for native `.smod` hosts (Stage 2).
//!
//! Built once when a schematic is loaded or its placement transform changes:
//! - resolves each transformed palette entry once through [`ItemMapping`] (the live
//!   game registry in-game, [`OfflineMapping`] elsewhere);
//! - counts materials per world `Y` layer and across the whole placement, splitting
//!   intersecting regions into AABB components so overlaps resolve exactly like
//!   [`Placement::wanted_ref`] without ever scanning unrelated empty space;
//! - filters [`LayerMode`] scopes, steps non-empty layers, and formats real stack
//!   sizes (`count -> stacks + remainder -> 27 x stack shulkers -> 54 x stack double chests`);
//! - combines totals with carried inventory counts (`Total / Carried / To gather`);
//! - serialises `schem.plan.v1` JSON / Markdown / TSV exports and the bounded TSV
//!   placement-state file. No world writes, no auto-printer.

use std::collections::BTreeMap;
use std::ops::Bound;

use crate::placement::{LayerMode, Placement};
use crate::report::{DOUBLE_CHEST_SLOTS, Json, SHULKER_SLOTS, item_for_state};
use crate::schematic::BlockState;
use crate::transform::{Mirror, Rotation};

pub const PLAN_SCHEMA: &str = "schem.plan.v1";
pub const STATE_SCHEMA: &str = "schem_planner.state.v1";
pub const DEFAULT_MAX_FILE_BYTES: usize = 16 << 20;
pub const DEFAULT_MAX_UNPACKED: usize = 64 << 20;
pub const MAX_STATE_BYTES: usize = 1 << 20;
pub const MAX_STATE_ROWS: usize = 4_096;

/// Water / lava cells counted as buckets when fluids are included.
pub fn is_fluid_state(state: &BlockState) -> bool {
    matches!(
        state.name.as_str(),
        "minecraft:water" | "minecraft:lava" | "minecraft:bubble_column"
    )
}

/// What one cell of a transformed block state asks the player to bring.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MappedState {
    /// Air, structure void, upper door / tall-plant half, bed head, moving piston, etc.
    Skip,
    /// `per` units of item `id` (`0 < per`), optionally a fluid bucket.
    Item { id: String, per: u64, fluid: bool },
    /// A block that takes items (`per > 0`) whose item this registry cannot name
    /// (e.g. an uninstalled mod's block): surfaced explicitly, never silently dropped.
    Unresolved { per: u64, fluid: bool },
}

/// Maps one transformed state to its item; called once per distinct palette entry per build.
pub trait ItemMapping {
    fn map(&self, state: &BlockState) -> MappedState;
}

/// Exact Stage 1 offline mapping (`report::item_for_state`).
#[derive(Clone, Copy, Debug, Default)]
pub struct OfflineMapping;

impl ItemMapping for OfflineMapping {
    fn map(&self, state: &BlockState) -> MappedState {
        let fluid = is_fluid_state(state);
        match item_for_state(state) {
            Some((id, per)) if per > 0 => MappedState::Item { id, per, fluid },
            _ => MappedState::Skip,
        }
    }
}

impl<F: Fn(&BlockState) -> MappedState> ItemMapping for F {
    fn map(&self, state: &BlockState) -> MappedState {
        self(state)
    }
}

/// Material and block totals for a placement or one layer scope.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Scope {
    pub blocks: u64,
    pub items: BTreeMap<String, u64>,
    pub item_units: u64,
    /// Full state string -> item units needed, for blocks with no resolvable item.
    pub unresolved: BTreeMap<String, u64>,
    pub unresolved_units: u64,
}

impl Scope {
    fn add(&mut self, state: &BlockState, mapped: &MappedState) {
        self.blocks = self.blocks.saturating_add(1);
        match mapped {
            MappedState::Skip => {}
            MappedState::Item { id, per, .. } => {
                add_count(&mut self.items, id, *per);
                self.item_units = self.item_units.saturating_add(*per);
            }
            MappedState::Unresolved { per, .. } => {
                add_count(&mut self.unresolved, &state.to_string_full(), *per);
                self.unresolved_units = self.unresolved_units.saturating_add(*per);
            }
        }
    }

    fn merge(&mut self, other: &Scope) {
        self.blocks = self.blocks.saturating_add(other.blocks);
        for (k, &v) in &other.items {
            add_count(&mut self.items, k, v);
        }
        for (k, &v) in &other.unresolved {
            add_count(&mut self.unresolved, k, v);
        }
        self.item_units = self.item_units.saturating_add(other.item_units);
        self.unresolved_units = self.unresolved_units.saturating_add(other.unresolved_units);
    }
}

fn add_count(map: &mut BTreeMap<String, u64>, key: &str, n: u64) {
    if n == 0 {
        return;
    }
    let slot = map.entry(key.to_string()).or_insert(0);
    *slot = slot.saturating_add(n);
}

/// One non-empty world `Y` row of a placed schematic.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerRow {
    pub y: i32,
    pub totals: Scope,
}

/// Precomputed material + per-layer view of a [`Placement`] at `revision`.
#[derive(Clone, Debug)]
pub struct PlacementPlan {
    pub revision: u64,
    pub include_fluids: bool,
    pub overlapping_regions: bool,
    all: Scope,
    layers: BTreeMap<i32, LayerRow>,
    world_y: (i32, i32),
}

#[derive(Default)]
struct Accumulator {
    all: Scope,
    layers: BTreeMap<i32, LayerRow>,
}

impl Accumulator {
    fn add(&mut self, wy: i32, state: &BlockState, mapped: &MappedState) {
        if state.is_air() || state.is_void() {
            return;
        }
        self.all.add(state, mapped);
        let row = self.layers.entry(wy).or_insert_with(|| LayerRow {
            y: wy,
            totals: Scope::default(),
        });
        row.totals.add(state, mapped);
    }
}

fn region_world_box(
    placement: &Placement,
    min: [i32; 3],
    size: [i32; 3],
) -> ([i32; 3], [i32; 3]) {
    let max = [0, 1, 2].map(|i| min[i] + size[i] - 1);
    let mut lo = [i32::MAX; 3];
    let mut hi = [i32::MIN; 3];
    for x in [min[0], max[0]] {
        for y in [min[1], max[1]] {
            for z in [min[2], max[2]] {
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

fn boxes_touch(a: ([i32; 3], [i32; 3]), b: ([i32; 3], [i32; 3])) -> bool {
    (0..3).all(|i| a.0[i] <= b.1[i] && b.0[i] <= a.1[i])
}

impl PlacementPlan {
    /// Resolves every distinct transformed palette entry once, then counts the placement.
    pub fn build(placement: &Placement, mapping: &dyn ItemMapping, include_fluids: bool) -> Self {
        let keep = |m: MappedState| match m {
            MappedState::Item { fluid: true, .. } | MappedState::Unresolved { fluid: true, .. }
                if !include_fluids =>
            {
                MappedState::Skip
            }
            other => other,
        };
        let resolved: Vec<Vec<MappedState>> = placement
            .palettes()
            .iter()
            .map(|pal| pal.iter().map(|s| keep(mapping.map(s))).collect())
            .collect();

        let regions = &placement.schematic.regions;
        let boxes: Vec<Option<([i32; 3], [i32; 3])>> = regions
            .iter()
            .map(|r| {
                if r.size.contains(&0) || r.volume() == 0 {
                    None
                } else {
                    Some(region_world_box(placement, r.min, r.size))
                }
            })
            .collect();

        // Union-find over intersecting region world boxes: disjoint regions take the direct
        // X/Z/Y pass; only an intersecting component's own box uses `wanted_ref` for overlaps.
        let n = regions.len();
        let mut parent: Vec<usize> = (0..n).collect();
        fn root(parent: &mut [usize], mut x: usize) -> usize {
            while parent[x] != x {
                parent[x] = parent[parent[x]];
                x = parent[x];
            }
            x
        }
        let mut overlapping = false;
        for (i, bi_opt) in boxes.iter().enumerate() {
            let Some(bi) = *bi_opt else { continue };
            for (j, bj_opt) in boxes.iter().enumerate().skip(i + 1) {
                let Some(bj) = *bj_opt else { continue };
                if boxes_touch(bi, bj) {
                    overlapping = true;
                    let (ri, rj) = (root(&mut parent, i), root(&mut parent, j));
                    if ri != rj {
                        parent[rj] = ri;
                    }
                }
            }
        }
        let mut comp_box: BTreeMap<usize, ([i32; 3], [i32; 3])> = BTreeMap::new();
        let mut comp_members = vec![0usize; n];
        for (i, b) in boxes.iter().enumerate() {
            if let Some(b) = *b {
                let r = root(&mut parent, i);
                comp_members[r] += 1;
                comp_box
                    .entry(r)
                    .and_modify(|acc| {
                        for k in 0..3 {
                            acc.0[k] = acc.0[k].min(b.0[k]);
                            acc.1[k] = acc.1[k].max(b.1[k]);
                        }
                    })
                    .or_insert(b);
            }
        }

        let mut acc = Accumulator::default();
        for (i, region) in regions.iter().enumerate() {
            if boxes[i].is_none() {
                continue;
            }
            let r = root(&mut parent, i);
            if comp_members[r] > 1 {
                continue;
            }
            let pal = &placement.palettes()[i];
            let map = &resolved[i];
            let [sx, sy, sz] = region.size;
            let base_y = placement.origin[1] + region.min[1];
            for y in 0..sy {
                let wy = base_y + y;
                for z in 0..sz {
                    for x in 0..sx {
                        let pi = region.palette_index([x, y, z]) as usize;
                        if let (Some(state), Some(mapped)) = (pal.get(pi), map.get(pi)) {
                            acc.add(wy, state, mapped);
                        }
                    }
                }
            }
        }
        for (r, members) in comp_members.into_iter().enumerate() {
            if members < 2 {
                continue;
            }
            let Some((lo, hi)) = comp_box.get(&r).copied() else {
                continue;
            };
            for wy in lo[1]..=hi[1] {
                for wz in lo[2]..=hi[2] {
                    for wx in lo[0]..=hi[0] {
                        if let Some(key) = placement.wanted_ref([wx, wy, wz]) {
                            let state = placement.palette_state(key);
                            if let Some(mapped) = resolved[key.0].get(key.1 as usize) {
                                acc.add(wy, state, mapped);
                            }
                        }
                    }
                }
            }
        }

        let (bounds_lo, bounds_hi) = placement.bounds();
        Self {
            revision: placement.revision,
            include_fluids,
            overlapping_regions: overlapping,
            all: acc.all,
            layers: acc.layers,
            world_y: (bounds_lo[1], bounds_hi[1]),
        }
    }

    /// Totals across the whole placement (ignores `LayerMode`).
    pub fn all(&self) -> &Scope {
        &self.all
    }

    /// Totals for `mode` (`All` clones the precomputed whole-placement scope).
    pub fn scope(&self, mode: LayerMode) -> Scope {
        if mode == LayerMode::All {
            return self.all.clone();
        }
        let mut out = Scope::default();
        for row in self.layers.values() {
            if mode.contains(row.y) {
                out.merge(&row.totals);
            }
        }
        out
    }

    /// Non-empty layers in ascending world `Y`.
    pub fn layers(&self) -> impl DoubleEndedIterator<Item = &LayerRow> + ExactSizeIterator {
        self.layers.values()
    }

    pub fn layer(&self, y: i32) -> Option<&LayerRow> {
        self.layers.get(&y)
    }

    /// Lowest and highest non-empty world `Y`, if any layer has blocks.
    pub fn non_empty_y(&self) -> Option<(i32, i32)> {
        Some((*self.layers.first_key_value()?.0, *self.layers.last_key_value()?.0))
    }

    /// Placement world `Y` span (including empty layers).
    pub fn world_y(&self) -> (i32, i32) {
        self.world_y
    }

    /// Next / previous layer from `current`: clamps to non-empty layers when `skip_empty`,
    /// otherwise to the placement's world `Y` box. Never wraps unexpectedly.
    pub fn step_layer(&self, current: i32, delta: i32, skip_empty: bool) -> i32 {
        if delta == 0 {
            return if skip_empty {
                self.nearest_non_empty(current).unwrap_or(current)
            } else {
                current.clamp(self.world_y.0, self.world_y.1)
            };
        }
        if !skip_empty || self.layers.is_empty() {
            let (lo, hi) = if skip_empty {
                self.non_empty_y().unwrap_or(self.world_y)
            } else {
                self.world_y
            };
            return current.saturating_add(delta).clamp(lo, hi);
        }
        let steps = delta.unsigned_abs() as usize;
        let mut y = current;
        for _ in 0..steps.min(self.layers.len()) {
            let next = if delta > 0 {
                self.layers
                    .range((Bound::Excluded(y), Bound::Unbounded))
                    .next()
                    .map(|(&k, _)| k)
            } else {
                self.layers.range(..y).next_back().map(|(&k, _)| k)
            };
            match next {
                Some(k) => y = k,
                None => break,
            }
        }
        y
    }

    /// Closest non-empty layer (`y` itself if non-empty, then lower before higher).
    pub fn nearest_non_empty(&self, y: i32) -> Option<i32> {
        if self.layers.contains_key(&y) {
            return Some(y);
        }
        let below = self.layers.range(..y).next_back().map(|(&k, _)| k);
        let above = self.layers.range(y..).next().map(|(&k, _)| k);
        match (below, above) {
            (Some(b), Some(a)) => Some(if i64::from(y) - i64::from(b) <= i64::from(a) - i64::from(y) { b } else { a }),
            (Some(b), None) => Some(b),
            (None, Some(a)) => Some(a),
            (None, None) => None,
        }
    }
}

/// `count` broken into stacks of `stack_size`, `27 x stack` shulkers and `54 x stack` double chests.
/// All arithmetic is saturating / overflow-free (`count == u64::MAX` included).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Breakdown {
    pub count: u64,
    pub stack_size: u64,
    pub stacks: u64,
    pub remainder: u64,
    pub shulker_boxes: u64,
    pub double_chests: u64,
}

pub const fn ceil_div(n: u64, d: u64) -> u64 {
    n / d + (n % d != 0) as u64
}

pub fn breakdown(count: u64, stack_size: u64) -> Breakdown {
    let s = stack_size.max(1);
    Breakdown {
        count,
        stack_size: s,
        stacks: count / s,
        remainder: count % s,
        shulker_boxes: ceil_div(count, s.saturating_mul(SHULKER_SLOTS)),
        double_chests: ceil_div(count, s.saturating_mul(DOUBLE_CHEST_SLOTS)),
    }
}

/// `3x64+5` style shorthand (plain ASCII `x` so RTL chat never reorders it).
pub fn compact_stacks(count: u64, stack_size: u64) -> String {
    let b = breakdown(count, stack_size);
    if b.stacks == 0 {
        return b.remainder.to_string();
    }
    if b.remainder == 0 {
        format!("{}x{}", b.stacks, b.stack_size)
    } else {
        format!("{}x{}+{}", b.stacks, b.stack_size, b.remainder)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum MaterialSort {
    #[default]
    ToGather,
    Total,
    Name,
}

impl MaterialSort {
    pub fn from_index(i: u32) -> Self {
        match i {
            1 => Self::Total,
            2 => Self::Name,
            _ => Self::ToGather,
        }
    }
}

/// One material row combining schematic need with what the player carries.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GatherRow {
    pub item: String,
    pub total: u64,
    pub carried: u64,
    pub to_gather: u64,
    pub need: Breakdown,
    pub remaining: Breakdown,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GatherSummary {
    pub rows: Vec<GatherRow>,
    pub total_units: u64,
    /// `sum(min(carried, total))`: units carried that this scope can actually use.
    pub useful_carried_units: u64,
    pub to_gather_units: u64,
    /// Sum of per-item ceilings for the full scope (a mixed shulker may hold less).
    pub shulker_boxes: u64,
    pub double_chests: u64,
    /// Sum of per-item ceilings for what is still to gather.
    pub remaining_shulker_boxes: u64,
}

pub fn gather(
    items: &BTreeMap<String, u64>,
    carried: &BTreeMap<String, u64>,
    stack_of: &dyn Fn(&str) -> u64,
    sort: MaterialSort,
) -> GatherSummary {
    let mut out = GatherSummary::default();
    for (item, &total) in items {
        if total == 0 {
            continue;
        }
        let have = carried.get(item).copied().unwrap_or(0);
        let left = total.saturating_sub(have);
        let stack = stack_of(item).max(1);
        let need = breakdown(total, stack);
        let remaining = breakdown(left, stack);
        out.total_units = out.total_units.saturating_add(total);
        out.useful_carried_units = out.useful_carried_units.saturating_add(have.min(total));
        out.to_gather_units = out.to_gather_units.saturating_add(left);
        out.shulker_boxes = out.shulker_boxes.saturating_add(need.shulker_boxes);
        out.double_chests = out.double_chests.saturating_add(need.double_chests);
        out.remaining_shulker_boxes = out.remaining_shulker_boxes.saturating_add(remaining.shulker_boxes);
        out.rows.push(GatherRow {
            item: item.clone(),
            total,
            carried: have,
            to_gather: left,
            need,
            remaining,
        });
    }
    match sort {
        MaterialSort::ToGather => out.rows.sort_by(|a, b| {
            b.to_gather
                .cmp(&a.to_gather)
                .then(b.total.cmp(&a.total))
                .then(a.item.cmp(&b.item))
        }),
        MaterialSort::Total => out
            .rows
            .sort_by(|a, b| b.total.cmp(&a.total).then(a.item.cmp(&b.item))),
        MaterialSort::Name => out.rows.sort_by(|a, b| a.item.cmp(&b.item)),
    }
    out
}

/// 1-based page slicing that never underflows on `page == 0` or `page_size == 0`.
pub fn page_window(total: usize, page: usize, page_size: usize) -> (usize, usize, usize, usize) {
    let size = page_size.max(1);
    let pages = total.div_ceil(size).max(1);
    let p = page.clamp(1, pages);
    let start = (p - 1) * size;
    let end = (start + size).min(total);
    (p, pages, start, end)
}

/// Sets a `LayerMode`'s anchor to world `y` (`All` stays `All`; `Range` spans `span` layers up).
pub fn anchor_layer(mode: LayerMode, y: i32, span: i32) -> LayerMode {
    match mode {
        LayerMode::All => LayerMode::All,
        LayerMode::Single(_) => LayerMode::Single(y),
        LayerMode::Above(_) => LayerMode::Above(y),
        LayerMode::Below(_) => LayerMode::Below(y),
        LayerMode::Range(_, _) => {
            let top = y.saturating_add(span.clamp(1, 64) - 1);
            LayerMode::Range(y, top)
        }
    }
}

pub fn layer_from_kind(kind: u32, y: i32, span: i32) -> LayerMode {
    match kind {
        1 => LayerMode::Single(y),
        2 => LayerMode::Above(y),
        3 => LayerMode::Below(y),
        4 => anchor_layer(LayerMode::Range(y, y), y, span),
        _ => LayerMode::All,
    }
}

pub fn cycle_mirror(m: Mirror) -> Mirror {
    match m {
        Mirror::None => Mirror::LeftRight,
        Mirror::LeftRight => Mirror::FrontBack,
        Mirror::FrontBack => Mirror::None,
    }
}

/// Short axis-explicit mirror label (`none`, `flip-z`, `flip-x`) matching vanilla `Mirror`.
pub fn mirror_axis(m: Mirror) -> &'static str {
    match m {
        Mirror::None => "none",
        Mirror::LeftRight => "flip-z",
        Mirror::FrontBack => "flip-x",
    }
}

/// Stable `LayerMode` token (`all`, `single:Y`, `above:Y`, `below:Y`, `range:A:B`).
pub fn layer_token(mode: LayerMode) -> String {
    match mode {
        LayerMode::All => "all".into(),
        LayerMode::Single(y) => format!("single:{y}"),
        LayerMode::Above(y) => format!("above:{y}"),
        LayerMode::Below(y) => format!("below:{y}"),
        LayerMode::Range(a, b) => format!("range:{}:{}", a.min(b), a.max(b)),
    }
}

pub fn parse_layer_token(text: &str) -> Result<LayerMode, String> {
    let mut parts = text.split(':');
    let kind = parts.next().unwrap_or("");
    let num = |s: Option<&str>| -> Result<i32, String> {
        s.ok_or_else(|| format!("invalid layer token {text:?}"))?
            .parse::<i32>()
            .map_err(|_| format!("invalid layer number in {text:?}"))
    };
    let mode = match kind {
        "all" => LayerMode::All,
        "single" => LayerMode::Single(num(parts.next())?),
        "above" => LayerMode::Above(num(parts.next())?),
        "below" => LayerMode::Below(num(parts.next())?),
        "range" => {
            let a = num(parts.next())?;
            let b = num(parts.next())?;
            LayerMode::Range(a.min(b), a.max(b))
        }
        _ => return Err(format!("unknown layer mode {text:?}")),
    };
    if parts.next().is_some() {
        return Err(format!("trailing fields in layer token {text:?}"));
    }
    Ok(mode)
}

/// Rejects separators, traversal, control characters and hidden names in player-supplied queries.
pub fn check_file_query(q: &str) -> Result<(), String> {
    let t = q.trim();
    if t.is_empty() || t.len() > 255 {
        return Err("schematic name must be 1..=255 bytes".into());
    }
    if t.starts_with('.') || t == "." || t == ".." {
        return Err("hidden or relative schematic names are not allowed".into());
    }
    if t
        .chars()
        .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':' | '"' | '<' | '>' | '|' | '?' | '*'))
    {
        return Err("schematic name contains a character a file name cannot use".into());
    }
    Ok(())
}

/// Export file stem: ASCII alphanumerics plus `-`/`_`, at most 48 chars, never `.`/`..`/empty.
pub fn export_stem(name: &str) -> String {
    let base = name
        .rsplit_once('.')
        .filter(|(head, ext)| {
            !head.is_empty()
                && crate::formats::EXTENSIONS
                    .iter()
                    .any(|known| known.trim_start_matches('.').eq_ignore_ascii_case(ext))
        })
        .map_or(name, |(head, _)| head);
    let mut out = String::new();
    let mut sep = false;
    for ch in base.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' {
            out.push(ch);
            sep = false;
        } else if !sep && !out.is_empty() {
            out.push('_');
            sep = true;
        }
        if out.len() >= 48 {
            break;
        }
    }
    let trimmed = out.trim_matches(['_', '.', '-']);
    if trimmed.is_empty() {
        "plan".into()
    } else {
        trimmed.chars().take(48).collect()
    }
}

/// Brigadier double-quoted phrase for a `RunCommand` / `SuggestCommand` click action.
pub fn quote_arg(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        if ch == '\\' || ch == '"' {
            out.push('\\');
        }
        out.push(ch);
    }
    out.push('"');
    out
}

/// A player's saved placement (`schem_planner.state.v1` TSV; no paths, file names only).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SavedPlacement {
    pub uuid: u128,
    pub dimension: String,
    pub file_name: String,
    pub origin: [i32; 3],
    pub rotation: Rotation,
    pub mirror: Mirror,
    pub layer_mode: LayerMode,
}

fn valid_dimension(s: &str) -> bool {
    let Some((ns, path)) = s.split_once(':') else {
        return false;
    };
    let part_ok = |p: &str, slash: bool| {
        !p.is_empty()
            && p.len() <= 128
            && p.bytes().all(|b| {
                b.is_ascii_lowercase()
                    || b.is_ascii_digit()
                    || matches!(b, b'_' | b'-' | b'.')
                    || (slash && b == b'/')
            })
    };
    part_ok(ns, false) && part_ok(path, true)
}

fn state_line(s: &SavedPlacement) -> Result<String, String> {
    check_file_query(&s.file_name)?;
    if !valid_dimension(&s.dimension) {
        return Err(format!("invalid dimension id {:?}", s.dimension));
    }
    Ok(format!(
        "{:032x}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
        s.uuid,
        s.dimension,
        s.file_name,
        s.origin[0],
        s.origin[1],
        s.origin[2],
        s.rotation.name(),
        s.mirror.name(),
        layer_token(s.layer_mode),
    ))
}

/// Serialises at most [`MAX_STATE_ROWS`] rows with a version header, deterministically by UUID.
pub fn encode_state(rows: &[SavedPlacement]) -> Result<String, String> {
    let mut sorted: Vec<&SavedPlacement> = rows.iter().take(MAX_STATE_ROWS + 1).collect();
    if sorted.len() > MAX_STATE_ROWS {
        return Err("too many saved placements".into());
    }
    sorted.sort_by_key(|r| r.uuid);
    let mut out = format!("# {STATE_SCHEMA}\n");
    for row in sorted {
        out.push_str(&state_line(row)?);
    }
    if out.len() > MAX_STATE_BYTES {
        return Err("saved placements exceed state size cap".into());
    }
    Ok(out)
}

/// Parses `schem_planner.state.v1`: wrong schema or malformed rows are refused as a whole so a
/// truncated write never silently drops other players' placements.
pub fn decode_state(text: &str) -> Result<Vec<SavedPlacement>, String> {
    if text.len() > MAX_STATE_BYTES {
        return Err("state file too large".into());
    }
    let mut lines = text.lines();
    let Some(header) = lines.next() else {
        return Ok(Vec::new());
    };
    if header.trim_end_matches('\r') != format!("# {STATE_SCHEMA}").as_str() {
        return Err("unsupported state schema".into());
    }
    let mut out: Vec<SavedPlacement> = Vec::new();
    for (idx, raw) in lines.enumerate() {
        let line = raw.trim_end_matches('\r');
        if line.is_empty() {
            continue;
        }
        if out.len() >= MAX_STATE_ROWS || line.len() > 640 {
            return Err(format!("state line {} exceeds limits", idx + 2));
        }
        let f: Vec<&str> = line.split('\t').collect();
        if f.len() != 9 {
            return Err(format!("state line {}: expected 9 fields", idx + 2));
        }
        let bad = |why: &str| format!("state line {}: {why}", idx + 2);
        if f[0].len() != 32 || !f[0].bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(bad("invalid uuid"));
        }
        let uuid = u128::from_str_radix(f[0], 16).map_err(|_| bad("invalid uuid"))?;
        if !valid_dimension(f[1]) {
            return Err(bad("invalid dimension"));
        }
        check_file_query(f[2]).map_err(|e| bad(&e))?;
        let coord = |s: &str| s.parse::<i32>().map_err(|_| bad("invalid coordinate"));
        let origin = [coord(f[3])?, coord(f[4])?, coord(f[5])?];
        let rotation = Rotation::parse(f[6])
            .filter(|r| r.name() == f[6])
            .ok_or_else(|| bad("invalid rotation"))?;
        let mirror = Mirror::parse(f[7])
            .filter(|m| m.name() == f[7])
            .ok_or_else(|| bad("invalid mirror"))?;
        let layer_mode = parse_layer_token(f[8]).map_err(|e| bad(&e))?;
        if out.iter().any(|r| r.uuid == uuid) {
            return Err(bad("duplicate player uuid"));
        }
        out.push(SavedPlacement {
            uuid,
            dimension: f[1].to_string(),
            file_name: f[2].to_string(),
            origin,
            rotation,
            mirror,
            layer_mode,
        });
    }
    Ok(out)
}

/// Placement + scope metadata written to `schem.plan.v1` exports.
#[derive(Clone, Debug)]
pub struct PlanMeta<'a> {
    pub file_name: &'a str,
    pub schematic_name: &'a str,
    pub author: &'a str,
    pub format: &'a str,
    pub litematic_version: i64,
    pub data_version: i64,
    pub game_data_version: Option<i32>,
    pub size: [i32; 3],
    pub bounds_min: [i32; 3],
    pub bounds_max: [i32; 3],
    pub origin: [i32; 3],
    pub rotation: Rotation,
    pub mirror: Mirror,
    pub layer_mode: LayerMode,
    pub include_fluids: bool,
}

fn rows_json(summary: &GatherSummary, names: &dyn Fn(&str) -> String) -> Vec<Json> {
    summary
        .rows
        .iter()
        .map(|r| {
            let display = names(&r.item);
            Json::object([
                ("carried", Json::uint(r.carried)),
                ("display_name", Json::str(&display)),
                ("double_chests", Json::uint(r.need.double_chests)),
                ("item", Json::str(&r.item)),
                ("remaining", Json::object([
                    ("count", Json::uint(r.remaining.count)),
                    ("double_chests", Json::uint(r.remaining.double_chests)),
                    ("remainder", Json::uint(r.remaining.remainder)),
                    ("shulker_boxes", Json::uint(r.remaining.shulker_boxes)),
                    ("stacks", Json::uint(r.remaining.stacks)),
                ])),
                ("remainder", Json::uint(r.need.remainder)),
                ("shulker_boxes", Json::uint(r.need.shulker_boxes)),
                ("stack_size", Json::uint(r.need.stack_size)),
                ("stacks", Json::uint(r.need.stacks)),
                ("to_gather", Json::uint(r.to_gather)),
                ("total", Json::uint(r.total)),
            ])
        })
        .collect()
}

/// Canonical `schem.plan.v1` JSON (same key/number/string rules as `schem.report.v1`).
pub fn export_json(
    meta: &PlanMeta<'_>,
    scope: &Scope,
    summary: &GatherSummary,
    plan: &PlacementPlan,
    names: &dyn Fn(&str) -> String,
) -> String {
    let layers: Vec<Json> = plan
        .layers()
        .filter(|l| meta.layer_mode.contains(l.y))
        .map(|l| {
            let mut items: Vec<(String, u64)> = l
                .totals
                .items
                .iter()
                .map(|(k, &v)| (k.clone(), v))
                .collect();
            items.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            Json::object([
                ("blocks", Json::uint(l.totals.blocks)),
                (
                    "items",
                    Json::Array(
                        items
                            .into_iter()
                            .map(|(item, count)| Json::object([("count", Json::uint(count)), ("item", Json::str(&item))]))
                            .collect(),
                    ),
                ),
                ("unresolved_units", Json::uint(l.totals.unresolved_units)),
                ("y", Json::int(i64::from(l.y))),
            ])
        })
        .collect();
    let mut unresolved: Vec<(String, u64)> = scope
        .unresolved
        .iter()
        .map(|(k, &v)| (k.clone(), v))
        .collect();
    unresolved.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let unresolved_json: Vec<Json> = unresolved
        .into_iter()
        .map(|(state, count)| Json::object([("count", Json::uint(count)), ("state", Json::str(&state))]))
        .collect();

    Json::object([
        ("author", Json::str(meta.author)),
        ("blocks", Json::uint(scope.blocks)),
        ("bounds_max", Json::ivec(meta.bounds_max)),
        ("bounds_min", Json::ivec(meta.bounds_min)),
        ("data_version", Json::int(meta.data_version)),
        ("double_chests_sum", Json::uint(summary.double_chests)),
        ("file", Json::str(meta.file_name)),
        ("format", Json::str(meta.format)),
        (
            "game_data_version",
            meta.game_data_version.map_or(Json::Null, |v| Json::int(i64::from(v))),
        ),
        ("include_fluids", Json::Bool(meta.include_fluids)),
        ("item_units", Json::uint(scope.item_units)),
        ("layer_mode", Json::str(&layer_token(meta.layer_mode))),
        ("layers", Json::Array(layers)),
        ("litematic_version", Json::int(meta.litematic_version)),
        ("materials", Json::Array(rows_json(summary, names))),
        ("mirror", Json::str(mirror_axis(meta.mirror))),
        ("name", Json::str(meta.schematic_name)),
        ("origin", Json::ivec(meta.origin)),
        ("overlapping_regions", Json::Bool(plan.overlapping_regions)),
        ("placement_revision", Json::uint(plan.revision)),
        ("remaining_shulker_boxes_sum", Json::uint(summary.remaining_shulker_boxes)),
        ("rotation_degrees", Json::int(i64::from(meta.rotation.quarter_turns()) * 90)),
        ("schema", Json::str(PLAN_SCHEMA)),
        ("shulker_boxes_sum", Json::uint(summary.shulker_boxes)),
        ("size", Json::ivec(meta.size)),
        ("to_gather_units", Json::uint(summary.to_gather_units)),
        ("total_blocks_all_layers", Json::uint(plan.all().blocks)),
        ("unresolved", Json::Array(unresolved_json)),
        ("unresolved_units", Json::uint(scope.unresolved_units)),
        ("useful_carried_units", Json::uint(summary.useful_carried_units)),
    ])
    .to_canonical_json()
}

fn md_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('|', "\\|").replace(['\n', '\r'], " ")
}

/// Spreadsheet-friendly TSV (CRLF rows, tabs/newlines stripped from labels).
pub fn export_tsv(_meta: &PlanMeta<'_>, summary: &GatherSummary, names: &dyn Fn(&str) -> String) -> String {
    let clean = |s: &str| s.replace(['\t', '\r', '\n'], " ");
    let mut out = String::from(
        "Item\tItem ID\tTotal\tStack Size\tStacks\tRemainder\tShulker Boxes\tDouble Chests\tCarried\tTo Gather\tTo Gather Shulkers\r\n",
    );
    for r in &summary.rows {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\r\n",
            clean(&names(&r.item)),
            r.item,
            r.total,
            r.need.stack_size,
            r.need.stacks,
            r.need.remainder,
            r.need.shulker_boxes,
            r.need.double_chests,
            r.carried,
            r.to_gather,
            r.remaining.shulker_boxes,
        ));
    }
    out
}

/// Phone-readable Markdown plan (English structure + live localized item names).
pub fn export_markdown(
    meta: &PlanMeta<'_>,
    scope: &Scope,
    summary: &GatherSummary,
    plan: &PlacementPlan,
    names: &dyn Fn(&str) -> String,
) -> String {
    let title = if meta.schematic_name.is_empty() {
        meta.file_name
    } else {
        meta.schematic_name
    };
    let escaped_author = md_escape(meta.author);
    let mut out = format!(
        "# {}\n\n- **File:** `{}` ({})\n- **Author:** {}\n- **Size:** {} x {} x {} · **Blocks (scope / all):** {} / {}\n- **Origin:** {}, {}, {} · **Rotation:** {} deg · **Mirror:** {}\n- **Layer mode:** `{}` · **Fluids:** {}\n- **DataVersion:** {} (game: {})\n- **Item units:** {} total · {} carried (usable) · **{} to gather**\n- **Containers (sum of per-item ceilings):** {} shulker boxes · {} double chests · {} shulkers still to gather\n\n",
        md_escape(title),
        md_escape(meta.file_name),
        md_escape(meta.format),
        if meta.author.is_empty() { "—" } else { escaped_author.as_str() },
        meta.size[0],
        meta.size[1],
        meta.size[2],
        scope.blocks,
        plan.all().blocks,
        meta.origin[0],
        meta.origin[1],
        meta.origin[2],
        meta.rotation.quarter_turns() * 90,
        mirror_axis(meta.mirror),
        layer_token(meta.layer_mode),
        meta.include_fluids,
        meta.data_version,
        meta.game_data_version.map_or("offline".into(), |v| v.to_string()),
        summary.total_units,
        summary.useful_carried_units,
        summary.to_gather_units,
        summary.shulker_boxes,
        summary.double_chests,
        summary.remaining_shulker_boxes,
    );
    if scope.unresolved_units > 0 {
        out.push_str(&format!(
            "> {} item units across {} block state(s) have no item in this registry (missing mod?).\n\n",
            scope.unresolved_units,
            scope.unresolved.len()
        ));
    }
    out.push_str("| Item | Item ID | Total | Stacks | Shulkers | Dbl chests | Carried | To gather |\n");
    out.push_str("| --- | --- | ---: | --- | ---: | ---: | ---: | ---: |\n");
    for r in &summary.rows {
        out.push_str(&format!(
            "| {} | `{}` | {} | `{}` | {} | {} | {} | {} |\n",
            md_escape(&names(&r.item)),
            r.item,
            r.total,
            compact_stacks(r.total, r.need.stack_size),
            r.need.shulker_boxes,
            r.need.double_chests,
            r.carried,
            r.to_gather,
        ));
    }
    out.push_str("\n## Layers in scope\n\n| World Y | Blocks | Top items |\n| ---: | ---: | --- |\n");
    for l in plan.layers().filter(|l| meta.layer_mode.contains(l.y)) {
        let mut top: Vec<(&String, &u64)> = l.totals.items.iter().collect();
        top.sort_by(|a, b| b.1.cmp(a.1).then(a.0.cmp(b.0)));
        let brief = top
            .into_iter()
            .take(3)
            .map(|(id, n)| format!("{} {}", md_escape(&names(id)), n))
            .collect::<Vec<_>>()
            .join(", ");
        out.push_str(&format!("| {} | {} | {} |\n", l.y, l.totals.blocks, brief));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schematic::{Metadata, Region, Schematic};
    use std::collections::BTreeMap;

    fn placement_demo() -> Placement {
        // 3 x 3 x 2 at rel min (-1, -2, 0): y rows 0 (2 blocks), 1 (empty), 2 (4 blocks incl. water).
        let stone = BlockState::new("minecraft:stone", &[]);
        let pearls = BlockState::new("minecraft:ender_pearl", &[]);
        let slab = BlockState::new("minecraft:oak_slab", &[("type", "double")]);
        let water = BlockState::new("minecraft:water", &[("level", "0")]);
        let air = BlockState::air();
        let r = Region::from_fn("main", [-1, -2, 0], [3, 3, 2], |[x, y, z]| match (x, y, z) {
            (_, 1, _) => air.clone(),
            (0, 0, 0) => stone.clone(),
            (1, 0, 1) => pearls.clone(),
            (0, 2, 0) => slab.clone(), // 2 oak slabs
            (1, 2, 1) => water.clone(),
            (2, 2, 0) => stone.clone(),
            _ => air.clone(),
        });
        let s = Schematic {
            version: 7,
            data_version: 4671,
            metadata: Metadata {
                name: "Demo | House".into(),
                author: "Tester".into(),
                ..Metadata::default()
            },
            regions: vec![r],
        };
        Placement::new("Demo House.litematic".into(), s, [100, 70, -40]).unwrap()
    }

    #[test]
    fn plan_counts_real_stacks_shulkers_chests_and_layers() {
        let p = placement_demo();
        let plan = PlacementPlan::build(&p, &OfflineMapping, true);
        assert_eq!(plan.all().blocks, 5);
        assert_eq!(plan.all().items.get("minecraft:oak_slab"), Some(&2));
        assert_eq!(plan.all().items.get("minecraft:water_bucket"), Some(&1));
        let ys: Vec<(i32, u64)> = plan.layers().map(|l| (l.y, l.totals.blocks)).collect();
        assert_eq!(ys, [(68, 2), (70, 3)], "world Y = origin.y + min.y + local y; empty y=69 omitted");

        let stacks = |id: &str| match id {
            "minecraft:ender_pearl" => 16,
            "minecraft:water_bucket" => 16,
            _ => 64,
        };
        let g = gather(&plan.all().items, &BTreeMap::new(), &stacks, MaterialSort::Total);
        let stone = g.rows.iter().find(|r| r.item == "minecraft:stone").unwrap();
        assert_eq!(stone.need.shulker_boxes, 1);
        assert_eq!(stone.need.double_chests, 1);
        assert_eq!(g.rows[0].item, "minecraft:oak_slab", "count tie breaks by item id");

        // 17 ender pearls = 1x16+1 -> 1 shulker (27*16 = 432); 433 pearls -> 2 shulkers.
        let b16 = breakdown(17, 16);
        assert_eq!((b16.stacks, b16.remainder, b16.shulker_boxes, b16.double_chests), (1, 1, 1, 1));
        assert_eq!(breakdown(432, 16).shulker_boxes, 1);
        assert_eq!(breakdown(433, 16).shulker_boxes, 2);
        assert_eq!(breakdown(864, 16).double_chests, 1);
        assert_eq!(breakdown(865, 16).double_chests, 2);
        // 1 tool (unstackable): each tool takes a slot -> 27 tools per shulker, 54 per double chest.
        assert_eq!(breakdown(27, 1).shulker_boxes, 1);
        assert_eq!(breakdown(28, 1).shulker_boxes, 2);
        assert_eq!(breakdown(55, 1).double_chests, 2);
        // Saturating extremes never overflow or divide by zero.
        let max = breakdown(u64::MAX, 0);
        assert_eq!(max.stack_size, 1);
        assert_eq!(max.shulker_boxes, ceil_div(u64::MAX, 27));
        assert_eq!(compact_stacks(197, 64), "3x64+5");
        assert_eq!(compact_stacks(128, 64), "2x64");
        assert_eq!(compact_stacks(5, 16), "5");
    }

    #[test]
    fn layer_modes_scopes_and_non_empty_stepping() {
        let p = placement_demo();
        let plan = PlacementPlan::build(&p, &OfflineMapping, true);
        assert_eq!(plan.scope(LayerMode::Single(68)).blocks, 2);
        assert_eq!(plan.scope(LayerMode::Above(69)).blocks, 3);
        assert_eq!(plan.scope(LayerMode::Below(69)).blocks, 2);
        assert_eq!(plan.scope(LayerMode::Range(68, 69)).blocks, 2);
        assert_eq!(plan.scope(LayerMode::All), plan.scope(LayerMode::Range(-100, 100)));
        assert!(!plan.scope(LayerMode::Above(69)).items.contains_key("minecraft:ender_pearl"));

        assert_eq!(plan.non_empty_y(), Some((68, 70)));
        assert_eq!(plan.step_layer(68, 1, true), 70, "skips empty y=69");
        assert_eq!(plan.step_layer(70, 1, true), 70, "clamps at top non-empty layer");
        assert_eq!(plan.step_layer(70, -1, true), 68);
        assert_eq!(plan.step_layer(68, -1, true), 68);
        assert_eq!(plan.step_layer(68, 1, false), 69);
        assert_eq!(plan.nearest_non_empty(69), Some(68));
        assert_eq!(plan.nearest_non_empty(500), Some(70));
        assert_eq!(plan.nearest_non_empty(-500), Some(68));
    }

    #[test]
    fn carried_counts_cap_at_total_and_sort_predictably() {
        let mut need = BTreeMap::from([
            ("minecraft:stone".into(), 100u64),
            ("minecraft:ender_pearl".into(), 32u64),
            ("minecraft:torch".into(), 10u64),
        ]);
        let carried = BTreeMap::from([
            ("minecraft:stone".into(), 140u64), // over-carried: useful = 100, left = 0
            ("minecraft:ender_pearl".into(), 15u64),
        ]);
        let g = gather(&need, &carried, &|id| if id.ends_with("pearl") { 16 } else { 64 }, MaterialSort::ToGather);
        assert_eq!(g.total_units, 142);
        assert_eq!(g.useful_carried_units, 115);
        assert_eq!(g.to_gather_units, 27);
        assert_eq!(g.rows.iter().map(|r| r.item.as_str()).collect::<Vec<_>>(), [
            "minecraft:ender_pearl",
            "minecraft:torch",
            "minecraft:stone",
        ]);
        assert_eq!(g.rows[0].remaining.shulker_boxes, 1);
        need.insert("minecraft:acacia_planks".into(), 5);
        let by_name = gather(&need, &BTreeMap::new(), &|_| 64, MaterialSort::Name);
        assert_eq!(by_name.rows[0].item, "minecraft:acacia_planks");
    }

    #[test]
    fn rotation_mirror_preserve_totals_and_y_and_match_offline_report() {
        let mut p = placement_demo();
        let base = PlacementPlan::build(&p, &OfflineMapping, true);
        for &r in &Rotation::ALL {
            for m in [Mirror::None, Mirror::LeftRight, Mirror::FrontBack] {
                p.set_rotation(r).unwrap();
                p.set_mirror(m).unwrap();
                let q = PlacementPlan::build(&p, &OfflineMapping, true);
                assert_eq!(q.all(), base.all(), "{r:?} {m:?}");
                assert_eq!(q.revision, p.revision);
            }
        }
        // Single-region totals match Stage 1 `report::analyze` material math.
        p.set_rotation(Rotation::None).unwrap();
        p.set_mirror(Mirror::None).unwrap();
        let rep = crate::report::analyze(&p.schematic, crate::formats::Format::Litematic, Default::default());
        let text = rep.to_canonical_json();
        let (schem, fmt) = crate::formats::from_root(crate::nbt::read_file_bytes(
            &p.schematic.to_bytes(),
            crate::schematic::MAX_UNPACKED,
        ).unwrap()).unwrap();
        let rep2 = crate::report::analyze(&schem, fmt, Default::default()).to_canonical_json();
        assert_eq!(text, rep2);
        assert!(rep2.contains("\"item\":\"minecraft:oak_slab\",\"remainder\":2"));
    }

    #[test]
    fn fluids_toggle_and_unresolved_states_are_explicit() {
        let p = placement_demo();
        let dry = PlacementPlan::build(&p, &OfflineMapping, false);
        assert!(!dry.all().items.contains_key("minecraft:water_bucket"));
        assert_eq!(dry.all().blocks, 5, "water still counts as a block cell");

        let mapper = |s: &BlockState| {
            if s.name == "minecraft:ender_pearl" {
                MappedState::Unresolved { per: 1, fluid: false }
            } else {
                OfflineMapping.map(s)
            }
        };
        let q = PlacementPlan::build(&p, &mapper, true);
        assert_eq!(q.all().unresolved.get("minecraft:ender_pearl"), Some(&1));
        assert_eq!(q.all().unresolved_units, 1);
        assert!(!q.all().items.contains_key("minecraft:ender_pearl"));
    }

    #[test]
    fn overlapping_regions_follow_wanted_ref_and_disjoint_regions_stay_exact() {
        let stone = BlockState::new("minecraft:stone", &[]);
        let dirt = BlockState::new("minecraft:dirt", &[]);
        let air = BlockState::air();
        let void_s = BlockState::new("minecraft:structure_void", &[]);
        // r0: stone at rel (0,0,0), void at (1,0,0); r1: air at (0,0,0), dirt at (1,0,0), stone at (2,0,0).
        let r0 = Region::from_fn("a", [0, 0, 0], [2, 1, 1], |[x, _, _]| if x == 0 { stone.clone() } else { void_s.clone() });
        let r1 = Region::from_fn("b", [0, 0, 0], [3, 1, 1], |[x, _, _]| match x {
            0 => air.clone(),
            1 => dirt.clone(),
            _ => stone.clone(),
        });
        let far = Region::from_fn("far", [50, 5, 50], [1, 1, 1], |_| dirt.clone());
        let s = Schematic {
            version: 7,
            data_version: 4671,
            metadata: Metadata::default(),
            regions: vec![r0, r1, far],
        };
        let p = Placement::placed("multi".into(), s, [10, 64, 10], Rotation::Clockwise90, Mirror::FrontBack).unwrap();
        let plan = PlacementPlan::build(&p, &OfflineMapping, true);
        assert!(plan.overlapping_regions);
        // Brute-force ground truth over placement bounds via `wanted_ref`.
        let (lo, hi) = p.bounds();
        let mut truth = Scope::default();
        let mut by_y: BTreeMap<i32, u64> = BTreeMap::new();
        for y in lo[1]..=hi[1] {
            for z in lo[2]..=hi[2] {
                for x in lo[0]..=hi[0] {
                    if let Some(w) = p.wanted([x, y, z]).filter(|w| !w.is_air() && !w.is_void()) {
                        truth.add(w, &OfflineMapping.map(w));
                        *by_y.entry(y).or_default() += 1;
                    }
                }
            }
        }
        assert_eq!(plan.all(), &truth);
        let got_y: BTreeMap<i32, u64> = plan.layers().map(|l| (l.y, l.totals.blocks)).collect();
        assert_eq!(got_y, by_y);
        // (0,0,0) keeps r0's stone (later air does not erase), (1,0,0) is r1's dirt,
        // (2,0,0) is r1's stone, and the far region contributes one dirt block.
        assert_eq!(truth.blocks, 4, "later non-air wins overlap; earlier block survives air; far counted once");
        assert_eq!(truth.items.get("minecraft:stone"), Some(&2));
        assert_eq!(truth.items.get("minecraft:dirt"), Some(&2));
    }

    #[test]
    fn names_tokens_pages_and_quoting_are_safe() {
        for bad in ["", "  ", "../x", ".hidden", "..", "a/b", "a\\b", "a:b", "a\nb", "x\0"] {
            assert!(check_file_query(bad).is_err(), "{bad:?}");
        }
        assert!(check_file_query("mansin medieval (v2).litematic").is_ok());
        assert_eq!(export_stem("mansin medieval (v2).litematic"), "mansin_medieval_v2");
        assert_eq!(export_stem("Castle.SCHEM"), "Castle");
        assert_eq!(export_stem("notes.v2.txt"), "notes_v2_txt");
        assert_eq!(export_stem(".../.."), "plan");
        assert_eq!(export_stem(&"a".repeat(90)), "a".repeat(48));
        assert_eq!(quote_arg("my \"big\" \\ house.litematic"), "\"my \\\"big\\\" \\\\ house.litematic\"");

        for m in [
            LayerMode::All,
            LayerMode::Single(-64),
            LayerMode::Above(70),
            LayerMode::Below(i32::MIN),
            LayerMode::Range(3, 9),
        ] {
            let t = layer_token(m);
            assert_eq!(parse_layer_token(&t).unwrap(), m);
        }
        assert_eq!(layer_token(LayerMode::Range(9, 3)), "range:3:9");
        assert_eq!(parse_layer_token("range:9:3").unwrap(), LayerMode::Range(3, 9));
        assert!(parse_layer_token("single:70:extra").is_err());
        assert!(parse_layer_token("range:1").is_err());
        assert_eq!(layer_from_kind(1, 64, 4), LayerMode::Single(64));
        assert_eq!(layer_from_kind(4, 64, 4), LayerMode::Range(64, 67));
        assert_eq!(anchor_layer(LayerMode::Range(1, 9), i32::MAX, 4), LayerMode::Range(i32::MAX, i32::MAX));
        assert_eq!(cycle_mirror(Mirror::FrontBack), Mirror::None);
        assert_eq!(mirror_axis(Mirror::LeftRight), "flip-z");
        assert_eq!(mirror_axis(Mirror::FrontBack), "flip-x");

        assert_eq!(page_window(0, 0, 0), (1, 1, 0, 0));
        assert_eq!(page_window(17, 3, 8), (3, 3, 16, 17));
        assert_eq!(page_window(17, 99, 8), (3, 3, 16, 17));
        assert_eq!(page_window(17, usize::MAX, 8).0, 3);
    }

    #[test]
    fn saved_state_roundtrips_and_refuses_corruption() {
        let rows = vec![
            SavedPlacement {
                uuid: 2,
                dimension: "minecraft:overworld".into(),
                file_name: "mansin medieval.litematic".into(),
                origin: [-120, 64, 900],
                rotation: Rotation::Clockwise90,
                mirror: Mirror::LeftRight,
                layer_mode: LayerMode::Range(64, 67),
            },
            SavedPlacement {
                uuid: 1,
                dimension: "minecraft:the_nether".into(),
                file_name: "hub.schem".into(),
                origin: [0, 32, -5],
                rotation: Rotation::None,
                mirror: Mirror::None,
                layer_mode: LayerMode::All,
            },
        ];
        let text = encode_state(&rows).unwrap();
        assert!(text.starts_with("# schem_planner.state.v1\n"));
        let decoded = decode_state(&text).unwrap();
        assert_eq!(decoded, vec![rows[1].clone(), rows[0].clone()]);
        assert!(decode_state("not our format\n").is_err());
        let mut dup = rows.clone();
        dup[1].uuid = 2;
        // Duplicate UUID is caught at decode, so craft text manually.
        let line = state_line(&dup[0]).unwrap();
        let bad = format!("# {STATE_SCHEMA}\n{line}{line}");
        assert!(decode_state(&bad).unwrap_err().contains("duplicate"));
        let traversal = SavedPlacement {
            file_name: "../escape.litematic".into(),
            ..rows[0].clone()
        };
        assert!(encode_state(&[traversal]).is_err());
        let bad_dim = SavedPlacement {
            dimension: "overworld".into(),
            ..rows[0].clone()
        };
        assert!(encode_state(&[bad_dim]).is_err());
    }

    #[test]
    fn plan_exports_are_canonical_and_escape_cells() {
        let p = placement_demo();
        let plan = PlacementPlan::build(&p, &OfflineMapping, true);
        let scope = plan.scope(LayerMode::All);
        let g = gather(&scope.items, &BTreeMap::from([("minecraft:stone".into(), 1u64)]), &|id| {
            if id == "minecraft:ender_pearl" { 16 } else { 64 }
        }, MaterialSort::Total);
        let meta = PlanMeta {
            file_name: &p.file_name,
            schematic_name: &p.schematic.metadata.name,
            author: &p.schematic.metadata.author,
            format: "Litematica",
            litematic_version: p.schematic.version,
            data_version: p.schematic.data_version,
            game_data_version: Some(4671),
            size: [3, 3, 2],
            bounds_min: p.bounds().0,
            bounds_max: p.bounds().1,
            origin: p.origin,
            rotation: p.rotation,
            mirror: p.mirror,
            layer_mode: LayerMode::All,
            include_fluids: true,
        };
        let names = |id: &str| if id == "minecraft:stone" { "Stone|Slab\tX".into() } else { id.to_string() };
        let json = export_json(&meta, &scope, &g, &plan, &names);
        assert_eq!(json, export_json(&meta, &scope, &g, &plan, &names));
        assert!(json.starts_with("{\"author\":\"Tester\",\"blocks\":5,"));
        assert!(json.contains("\"schema\":\"schem.plan.v1\""));
        assert!(json.contains("\"to_gather\":1,\"total\":2"));
        let md = export_markdown(&meta, &scope, &g, &plan, &names);
        assert!(md.contains("Demo \\| House"));
        assert!(md.contains("Stone\\|Slab"));
        assert!(!md.contains("Stone|Slab"));
        let tsv = export_tsv(&meta, &g, &names);
        assert!(tsv.contains("Stone|Slab X\tminecraft:stone\t2\t64"));
        assert!(!tsv.contains("Slab\tX\tminecraft:stone"));
    }
}

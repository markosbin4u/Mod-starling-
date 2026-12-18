//! Per-player planner sessions, live game-registry mapping, bounded layer progress and
//! throttled personal HUD rendering. No world writes, no per-tick disk I/O, no volume scans.

use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use mod_api::{
    BlockKey, BlockState as GameState, BlockStates, Host, HostBlockStates, Identifier, ItemIdLookup,
    ItemKey, ItemStack, PlayerRef, ServerHost, Sidebar, SidebarLine, Text,
};
use schem_core::materials::{items_for_state, planted_by};
use schem_core::placement::{LayerMode, Placement};
use schem_core::plan::{
    self, GatherSummary, ItemMapping, MappedState, MaterialSort, PlacementPlan, SavedPlacement,
};
use schem_core::report::item_for_state;
use schem_core::schematic::BlockState as SchemState;
use schem_core::transform::Mirror;

use crate::auto_core::{AutoState, MineTarget, PlaceCost};
use crate::holo_core::{
    FrameMode, HoloColors, HoloMode, HoloSync, MAX_DIRTY_CHUNKS, MAX_DIRTY_POSITIONS, PlacedStyle,
    TintMode, encode_layer, fnv1a64,
};

use crate::text::{
    AQUA, GOLD, GRAY, GREEN, RED, WHITE, YELLOW, auto_pause_short, colored, layer_label, s,
    short_layer_label, tr0, tr1, tr2, tr5, tr6, truncate_chars,
};

/// One layer entry scans at most this many non-air schematic cells against loaded chunks.
pub const MAX_LAYER_PROBE: usize = 8_192;
/// Minimum ticks between HUD refreshes per player (0.5 s at 20 TPS).
pub const HUD_MIN_INTERVAL: u64 = 10;
/// Action-bar lines fade in vanilla; re-send an unchanged action bar at most every 2 s.
pub const ACTIONBAR_KEEPALIVE: u64 = 40;
/// Sidebar re-send heartbeat when nothing changed (5 s).
pub const SIDEBAR_KEEPALIVE: u64 = 100;
/// Debounce for persisting `schem_planner.state.tsv` after origin / rotation / layer edits.
pub const SAVE_DEBOUNCE_TICKS: u64 = 40;
pub const STATE_FILE: &str = "schem_planner.state.tsv";

/// The file that remembers each player's hologram look.
pub const HOLO_FILE: &str = "schem_planner.holo.tsv";
/// Minimum server ticks between coalesced hologram dirty flushes (0.2 s at 20 TPS).
pub const HOLO_FLUSH_INTERVAL: u64 = 4;
/// Small per-edit batches (manual placement / breaking and `auto_burst <= 4` + companions) flush on
/// the next server tick instead of waiting for the 4-tick coalescing window. Integrated servers do
/// not fire `client_block_changed`, so this removes up to 150 ms of stale-shell overlap on phones.
pub const FAST_HOLO_DIRTY_MAX: usize = 8;
/// Phone-safe sidebar width caps: a narrower box keeps the centered title clear of Starling's
/// top-right touch key button (`M`) while fitting label + `have/need` stacks on one row.
const SIDEBAR_NAME_COMPACT: usize = 12;
const SIDEBAR_NAME_FULL: usize = 16;
const SIDEBAR_ITEM_COMPACT: usize = 13;
const SIDEBAR_ITEM_FULL: usize = 18;

pub fn sidebar_width_caps(compact: bool) -> (usize, usize) {
    if compact {
        (SIDEBAR_NAME_COMPACT, SIDEBAR_ITEM_COMPACT)
    } else {
        (SIDEBAR_NAME_FULL, SIDEBAR_ITEM_FULL)
    }
}
/// Default ghost model opacity percentage (`12..=90`): clearer true block models than v0.3.0's 45%.
pub const DEFAULT_HOLO_ALPHA: u32 = 60;
/// Default verifier face overlay opacity percentage (`0..=80`) for wrong/extra/optional shells.
/// Litematica's `0x4C` is 30%; 35% keeps red/orange/magenta shells readable without cyan wash.
pub const DEFAULT_HOLO_OVERLAY_ALPHA: u32 = 35;
pub const DEFAULT_HOLO_RADIUS: u32 = 96;
pub const DEFAULT_HOLO_MAX_MODELS: usize = 4_096;
pub const DEFAULT_HOLO_MAX_QUADS: usize = 4_096;
pub const DEFAULT_HOLO_MAX_SECTIONS: usize = 64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Prefs {
    pub enabled: bool,
    pub include_fluids: bool,
    pub restore_on_join: bool,
    pub hud_mode: u32,
    pub hud_lines: usize,
    pub hud_compact: bool,
    pub layer_scope: u32,
    pub range_span: i32,
    pub skip_empty_layers: bool,
    pub material_sort: MaterialSort,
    pub holo_mode: HoloMode,
    pub holo_placed: PlacedStyle,
    pub holo_tint: TintMode,
    pub holo_frame: FrameMode,
    pub holo_alpha: u32,
    pub holo_overlay_alpha: u32,
    pub holo_radius: u32,
    pub holo_max_models: usize,
    pub holo_max_quads: usize,
    pub holo_max_sections: usize,
    pub holo_cull_inner: bool,
    pub holo_show_extra: bool,
    pub holo_colors: HoloColors,
    /// Whether players may opt in per session (`/schem auto on`); auto-place itself is always OFF
    /// by default and never restored on join.
    pub auto_place_allow: bool,
    pub auto_interval: u32,
    pub auto_burst: u32,
    /// Tenths of a block (`45` = 4.5 blocks).
    pub auto_reach_tenths: u32,
    pub auto_sound: bool,
    /// Replace wrong (red / orange) schematic cells from real carried items, mining the wrong block
    /// at vanilla speed with hotbar tool-harvest checks first. **Default ON** in mod Settings;
    /// auto-place itself still starts OFF per player.
    pub auto_replace_wrong: bool,
    /// Policy gate for one-click Easy Place (Litematica `easyPlaceMode`).
    pub easy_place_allow: bool,
    /// How the quick touch bar looks: on/off, side, vertical offset and scale (A7, 0.6.1).
    pub bar: crate::bar_core::BarStyle,
    /// Default per-player Easy Place state when `enabled_override` is `None` (**ON** since v0.3.6;
    /// `/schem easy off` opts out for the session). Still requires `enabled && easy_place_allow`.
    pub easy_place_default: bool,
    /// Litematica `easyPlaceHoldEnabled` (**ON**): holding Use keeps placing at vanilla's repeat delay;
    /// `/schem easy hold` overrides it per session.
    pub easy_place_hold: bool,
    /// Easy Place may set a block with nothing under it, fixing it to the nearest neighbour.
    pub easy_place_floating: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            enabled: true,
            include_fluids: true,
            restore_on_join: true,
            hud_mode: 1,
            hud_lines: 4,
            hud_compact: true,
            layer_scope: 0,
            range_span: 5,
            skip_empty_layers: true,
            material_sort: MaterialSort::ToGather,
            holo_mode: HoloMode::Layer,
            holo_placed: PlacedStyle::Hidden,
            holo_tint: TintMode::Balanced,
            holo_frame: FrameMode::Layer,
            holo_alpha: DEFAULT_HOLO_ALPHA,
            holo_overlay_alpha: DEFAULT_HOLO_OVERLAY_ALPHA,
            holo_radius: DEFAULT_HOLO_RADIUS,
            holo_max_models: DEFAULT_HOLO_MAX_MODELS,
            holo_max_quads: DEFAULT_HOLO_MAX_QUADS,
            holo_max_sections: DEFAULT_HOLO_MAX_SECTIONS,
            holo_cull_inner: true,
            holo_show_extra: true,
            holo_colors: HoloColors::default(),
            auto_place_allow: true,
            auto_interval: crate::auto_core::DEFAULT_AUTO_INTERVAL,
            auto_burst: crate::auto_core::DEFAULT_AUTO_BURST,
            auto_reach_tenths: crate::auto_core::DEFAULT_REACH_TENTHS,
            auto_sound: true,
            auto_replace_wrong: true,
            easy_place_allow: true,
            bar: crate::bar_core::BarStyle::default(),
            easy_place_default: true,
            easy_place_hold: true,
            easy_place_floating: false,
        }
    }
}

impl Prefs {
    pub fn default_layer(self, y: i32) -> LayerMode {
        plan::layer_from_kind(self.layer_scope, y, self.range_span)
    }

    /// Fields that change already-extracted section batches (radius and draw caps do not).
    pub fn holo_render_sig(self) -> u64 {
        let c = self.holo_colors;
        let mut bytes = [0u8; 26];
        bytes[0] = u8::from(self.holo_cull_inner);
        bytes[1] = u8::from(self.holo_show_extra);
        bytes[2..6].copy_from_slice(&self.holo_alpha.to_le_bytes());
        bytes[6..10].copy_from_slice(&self.holo_overlay_alpha.to_le_bytes());
        for (i, rgb) in [c.missing, c.wrong_block, c.wrong_state, c.extra, c.placed]
            .into_iter()
            .enumerate()
        {
            // Palette color sliders mask to 24 bits; pack 3 bytes each so 5 * 3 fits after byte 10.
            let at = 10 + i * 3;
            let v = (rgb & 0x00FF_FFFF).to_le_bytes();
            bytes[at..at + 3].copy_from_slice(&v[..3]);
        }
        bytes[25] = self.holo_tint as u8;
        fnv1a64(&bytes)
    }
}

/// Cached live item metadata: process-local key, real `max_stack_size`, localized `hover_name`.
#[derive(Clone, Debug)]
pub struct ItemMeta {
    pub key: Option<ItemKey>,
    pub stack_size: u64,
    pub display: String,
}

#[derive(Default)]
pub struct ItemTable {
    by_id: BTreeMap<String, ItemMeta>,
}

fn short_item_id(id: &str) -> String {
    id.strip_prefix("minecraft:").unwrap_or(id).replace('_', " ")
}

impl ItemTable {
    pub fn resolve(&mut self, host: &dyn Host, id: &str) -> &ItemMeta {
        if !self.by_id.contains_key(id) {
            let key = Identifier::parse(id)
                .ok()
                .and_then(|ident| ItemIdLookup::item_key_of(host, &ident));
            let stack_size = key
                .and_then(|k| host.max_stack_size(k))
                .filter(|&n| n > 0)
                .map_or(64, u64::from);
            let display = key
                .and_then(|k| host.hover_name(&ItemStack::of(k)).ok())
                .map(|t| host.text_string(&t))
                .filter(|name| !name.trim().is_empty())
                .unwrap_or_else(|| short_item_id(id));
            self.by_id.insert(
                id.to_string(),
                ItemMeta {
                    key,
                    stack_size,
                    display,
                },
            );
        }
        // Guaranteed present: inserted above when absent.
        &self.by_id[id]
    }

    pub fn stack_of(&self, id: &str) -> u64 {
        self.by_id.get(id).map_or(64, |m| m.stack_size)
    }

    pub fn key_of(&self, id: &str) -> Option<ItemKey> {
        self.by_id.get(id).and_then(|m| m.key)
    }

    pub fn name_of(&self, id: &str) -> String {
        self.by_id
            .get(id)
            .map(|m| m.display.clone())
            .unwrap_or_else(|| short_item_id(id))
    }
}

fn item_exists(host: &dyn Host, id: &str) -> bool {
    Identifier::parse(id)
        .ok()
        .and_then(|ident| ItemIdLookup::item_key_of(host, &ident))
        .is_some()
}

/// Whether one cell of a fluid state actually asks the player for an item (A8).
///
/// Only a **source** block does: a bucket places its own source and the game flows the rest, so
/// counting a bucket per flowing cell asked for 1,578 water buckets on a one-bucket pond. A
/// `level` other than `0` is flowing water/lava, and a bubble column is made by soul sand or
/// magma, not by a bucket at all.
pub fn fluid_carries_item(state: &SchemState) -> bool {
    match state.name.as_str() {
        "minecraft:water" | "minecraft:lava" => state.prop("level").is_none_or(|l| l == "0"),
        "minecraft:bubble_column" => false,
        _ => true,
    }
}

/// Live block -> item resolution. Called at most once per distinct palette entry per plan build.
/// Prefers the game's own `Block.asItem` (including modded blocks and standing/wall variants),
/// while keeping crop/stem `planted_by` and fluid buckets aligned with Stage 1 material rules.
pub fn live_item_id(host: &dyn Host, state: &SchemState) -> Option<String> {
    match state.name.as_str() {
        // A8: only a source cell needs a bucket; `fluid_carries_item` already turns a flowing
        // cell into `Skip`, so reaching here means this is the source.
        "minecraft:water" => return Some("minecraft:water_bucket".into()),
        "minecraft:lava" => return Some("minecraft:lava_bucket".into()),
        // A bubble column is made by a soul sand / magma block, not by a bucket.
        "minecraft:bubble_column" => return None,
        _ => {}
    }
    if let Some(seed) = planted_by(&state.name)
        && item_exists(host, seed)
    {
        return Some(seed.to_string());
    }
    let game_state = host
        .block_state_id(&state.to_string_full())
        .or_else(|| host.block_state_id(&state.name));
    let live_block_item = game_state
        .and_then(|st| host.block_item(st.block()))
        .and_then(|ik| ItemIdLookup::item_id_of(host, ik))
        .filter(|id| *id != "minecraft:air" && item_exists(host, id))
        .map(str::to_string);
    if let Some(id) = live_block_item {
        return Some(id);
    }
    let fallback = item_for_state(state).map(|(id, _)| id);
    if let Some(id) = fallback
        && (game_state.is_some() || item_exists(host, &id))
    {
        if item_exists(host, &id) {
            return Some(id);
        }
        // Potted plants have no `potted_*` item; the pot itself is what the player brings.
        if state.name.starts_with("minecraft:potted_") && item_exists(host, "minecraft:flower_pot") {
            return Some("minecraft:flower_pot".into());
        }
    }
    None
}

pub struct LiveMapping<'a> {
    host: &'a dyn Host,
    items: &'a RefCell<ItemTable>,
}

impl ItemMapping for LiveMapping<'_> {
    fn map(&self, state: &SchemState) -> MappedState {
        let per = u64::from(items_for_state(state));
        if per == 0 || state.is_air() || state.is_void() || !fluid_carries_item(state) {
            return MappedState::Skip;
        }
        let fluid = plan::is_fluid_state(state);
        match live_item_id(self.host, state) {
            Some(id) => {
                let known = self.items.borrow_mut().resolve(self.host, &id).key.is_some();
                if known {
                    MappedState::Item { id, per, fluid }
                } else {
                    MappedState::Unresolved { per, fluid }
                }
            }
            None => MappedState::Unresolved { per, fluid },
        }
    }
}

/// Resolved game state for one transformed palette entry (exact handle + block-only fallback).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TargetState {
    pub exact: Option<GameState>,
    pub block: Option<BlockKey>,
}

impl TargetState {
    pub fn resolve(host: &dyn Host, state: &SchemState) -> Self {
        let full = host.block_state_id(&state.to_string_full());
        let loose = full.or_else(|| host.block_state_id(&state.name));
        let block = loose
            .map(GameState::block)
            .or_else(|| host.block_key(&state.name));
        Self {
            exact: loose,
            block,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CellStatus {
    Placed,
    Missing,
    Wrong,
    Unknown,
}

/// Classify one cell: exact `BlockState` handle match first; if the schematic's property set
/// no longer parses on this game version, fall back to the resolved block. Replaceable states
/// (grass, snow layer, water, air) count as still missing rather than wrong.
pub fn classify_cell(
    host: &dyn Host,
    target: TargetState,
    want_air: bool,
    got: Option<GameState>,
) -> CellStatus {
    classify_with(&host.block_states(), target, want_air, got)
}

/// Same classification from either `host.block_states()` or `LevelHost::block_states()`,
/// so `block_changed` needs no `Host` borrow and no world read.
pub fn classify_with(
    states: &BlockStates<'_>,
    target: TargetState,
    want_air: bool,
    got: Option<GameState>,
) -> CellStatus {
    let Some(actual) = got else {
        return CellStatus::Unknown;
    };
    let actual_air = states.is_air(actual).unwrap_or(false);
    if want_air {
        return if actual_air {
            CellStatus::Placed
        } else {
            CellStatus::Wrong
        };
    }
    if target.exact == Some(actual)
        || (target.exact.is_none() && target.block.is_some() && target.block == Some(actual.block()))
    {
        return CellStatus::Placed;
    }
    if actual_air || states.replaceable(actual).unwrap_or(false) {
        CellStatus::Missing
    } else {
        CellStatus::Wrong
    }
}

/// Live tally for one world `Y` layer. Scanned once on entry with a hard probe cap, then kept
/// current in O(1) from `BlockChangedEvent.old` / `.new` without reading the world again.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LayerProgress {
    pub y: i32,
    pub revision: u64,
    pub total: u64,
    pub placed: u64,
    pub missing: u64,
    pub wrong: u64,
    pub unknown: u64,
    pub complete: bool,
}

impl LayerProgress {
    pub fn bump(&mut self, status: CellStatus, delta: i64) {
        let slot = match status {
            CellStatus::Placed => &mut self.placed,
            CellStatus::Missing => &mut self.missing,
            CellStatus::Wrong => &mut self.wrong,
            CellStatus::Unknown => &mut self.unknown,
        };
        *slot = slot.saturating_add_signed(delta);
    }
}

/// How many non-air cells of `placement` sit at world `y` (schematic-only, no world reads).
pub fn count_layer_cells(placement: &Placement, y: i32) -> u64 {
    let mut total = 0u64;
    placement.for_each_block(
        |w| w[1] == y,
        |_, _| total = total.saturating_add(1),
    );
    total
}

pub fn scan_layer(
    host: &dyn Host,
    level: mod_api::LevelRef,
    placement: &Placement,
    targets: &[Vec<TargetState>],
    y: i32,
) -> LayerProgress {
    let total = count_layer_cells(placement, y);
    let mut out = LayerProgress {
        y,
        revision: placement.revision,
        total,
        placed: 0,
        missing: 0,
        wrong: 0,
        unknown: 0,
        complete: true,
    };
    let mut visited = 0usize;
    // `for_each_block` holds both closures at once: `Cell` lets the filter read the cap flag
    // while the visitor sets it through `&self`, with no aliased `&mut` borrow (E0502).
    let capped = Cell::new(false);
    placement.for_each_block(
        |w| w[1] == y && !capped.get(),
        |w, state| {
            if visited >= MAX_LAYER_PROBE {
                capped.set(true);
                return;
            }
            visited += 1;
            let target = placement
                .wanted_ref(w)
                .and_then(|r| targets.get(r.0).and_then(|p| p.get(r.1 as usize)))
                .copied()
                .unwrap_or_else(|| TargetState::resolve(host, state));
            let got = level.block_state(host, w);
            out.bump(classify_cell(host, target, false, got), 1);
        },
    );
    out.complete = !capped.get();
    out
}

/// Pure per-player state. Wrapped in a `Mutex` by `Mod`; never holds host borrows across calls.
pub struct Session {
    pub placement: Placement,
    pub format_name: String,
    pub litematic_version: i64,
    pub dimension: String,
    pub layer_mode: LayerMode,
    pub plan: PlacementPlan,
    pub targets: Vec<Vec<TargetState>>,
    /// Item cost per `(region, palette_index)` parallel to `targets` (O(1) auto-place lookup).
    pub place_costs: Vec<Vec<PlaceCost>>,
    pub items: ItemTable,
    pub carried: BTreeMap<String, u64>,
    pub inv_dirty: bool,
    pub progress: Option<LayerProgress>,
    pub last_tracked_y: Option<i32>,
    pub hud_mode_override: Option<u32>,
    pub hud_compact_override: Option<bool>,
    /// In `All` layer mode, show tracked-layer materials instead of whole-build totals.
    pub hud_items_layer: bool,
    pub panel_compact: bool,
    pub sort_override: Option<MaterialSort>,
    pub source_hash: u64,
    pub load_id: u32,
    pub holo_mode_override: Option<HoloMode>,
    pub holo_placed_override: Option<PlacedStyle>,
    pub holo_tint_override: Option<TintMode>,
    pub holo_frame_override: Option<FrameMode>,
    pub holo_alpha_override: Option<u32>,
    pub holo_radius_override: Option<u32>,
    pub holo_refresh: u32,
    pub holo_full: bool,
    pub holo_dirty: Vec<[i32; 3]>,
    pub holo_chunks: Vec<[i32; 2]>,
    pub last_holo_sig: Option<u64>,
    pub last_holo_flush_tick: u64,
    pub move_step: i32,
    /// Per-session wrong-block replacement override (`None` follows Settings, default ON).
    pub auto_replace_wrong_override: Option<bool>,
    /// Opt-in Survival auto-placer state (always starts OFF; never persisted).
    pub auto: AutoState,
    /// One-click Easy Place state (default ON via Settings; never instant-breaks wrong blocks).
    pub easy: crate::easy_core::EasyState,
    /// Dig cancelled from a `&dyn Host`-only hook (`rebuild` / `setting_changed`); `server_tick`
    /// clears its crack stage and restores the hotbar slot once `&mut dyn ServerHost` is available.
    pub orphan_mine: Option<MineTarget>,
    pub last_control_tick: Option<u64>,
    pub sidebar_shown: bool,
    pub last_hud_tick: u64,
    pub last_action_tick: u64,
    pub last_sidebar_sig: u64,
    pub cached_action: Option<Text>,
    pub cached_sidebar: Option<Sidebar>,
}

impl Session {
    pub fn build(
        host: &dyn Host,
        mut placement: Placement,
        format_name: String,
        litematic_version: i64,
        dimension: String,
        layer_mode: LayerMode,
        include_fluids: bool,
    ) -> Result<Self, String> {
        placement
            .set_origin(placement.origin)
            .map_err(|e| e.to_string())?;
        let items = RefCell::new(ItemTable::default());
        let mapping = LiveMapping {
            host,
            items: &items,
        };
        let plan = PlacementPlan::build(&placement, &mapping, include_fluids);
        let targets = resolve_targets(host, &placement);
        let items = items.into_inner();
        let place_costs = resolve_place_costs(host, &placement, &items, include_fluids);
        Ok(Self {
            placement,
            format_name,
            litematic_version,
            dimension,
            layer_mode,
            plan,
            targets,
            place_costs,
            items,
            carried: BTreeMap::new(),
            inv_dirty: true,
            progress: None,
            last_tracked_y: None,
            hud_mode_override: None,
            hud_compact_override: None,
            hud_items_layer: false,
            panel_compact: true,
            sort_override: None,
            source_hash: 0,
            load_id: 0,
            holo_mode_override: None,
            holo_placed_override: None,
            holo_tint_override: None,
            holo_frame_override: None,
            holo_alpha_override: None,
            holo_radius_override: None,
            holo_refresh: 0,
            holo_full: true,
            holo_dirty: Vec::new(),
            holo_chunks: Vec::new(),
            last_holo_sig: None,
            last_holo_flush_tick: 0,
            move_step: 1,
            auto_replace_wrong_override: None,
            auto: AutoState::default(),
            easy: crate::easy_core::EasyState::default(),
            orphan_mine: None,
            last_control_tick: None,
            sidebar_shown: false,
            last_hud_tick: 0,
            last_action_tick: 0,
            last_sidebar_sig: u64::MAX,
            cached_action: None,
            cached_sidebar: None,
        })
    }

    /// Rebuild plan + state handles after any transform / fluid-setting change, keyed by `revision`.
    pub fn rebuild(&mut self, host: &dyn Host, include_fluids: bool) {
        // Moving / rotating / mirroring changes world targets: pause auto-place so the player
        // explicitly re-arms it for the new transform instead of writing into shifted cells.
        self.stop_auto_readonly();
        let items = RefCell::new(std::mem::take(&mut self.items));
        let mapping = LiveMapping {
            host,
            items: &items,
        };
        self.plan = PlacementPlan::build(&self.placement, &mapping, include_fluids);
        self.targets = resolve_targets(host, &self.placement);
        self.items = items.into_inner();
        self.place_costs = resolve_place_costs(host, &self.placement, &self.items, include_fluids);
        self.progress = None;
        self.last_tracked_y = None;
        self.inv_dirty = true;
        self.request_holo_full();
        self.invalidate_hud();
    }

    /// Stop auto-place and return any active dig so the caller (outside `Store`) can clear its
    /// crack packet and restore an auto-selected hotbar tool slot.
    pub fn stop_auto(&mut self) -> Option<MineTarget> {
        let mine = self.auto.mining.take();
        if self.auto.enabled || self.auto.pause.is_some() || mine.is_some() {
            self.auto.stop();
            self.invalidate_hud();
        }
        mine
    }

    /// Cancel only an active wrong-block dig (auto-place itself keeps running on missing cells).
    pub fn cancel_mining(&mut self) -> Option<MineTarget> {
        let mine = self.auto.mining.take();
        if mine.is_some() {
            self.invalidate_hud();
        }
        mine
    }

    /// Stop auto-place where only `&dyn Host` exists: park any active dig for `server_tick` cleanup.
    pub fn stop_auto_readonly(&mut self) {
        let mine = self.stop_auto();
        if let Some(mine) = mine {
            self.orphan_mine = Some(mine);
        }
    }

    pub fn take_orphan_mine(&mut self) -> Option<MineTarget> {
        self.orphan_mine.take()
    }

    pub fn effective_replace_wrong(&self, prefs: Prefs) -> bool {
        self.auto_replace_wrong_override
            .unwrap_or(prefs.auto_replace_wrong)
    }

    pub fn effective_easy_place(&self, prefs: Prefs) -> bool {
        self.easy
            .effective(prefs.easy_place_allow, prefs.easy_place_default)
    }

    pub fn effective_easy_hold(&self, prefs: Prefs) -> bool {
        self.easy.hold(prefs.easy_place_hold)
    }

    pub fn invalidate_hud(&mut self) {
        self.last_sidebar_sig = u64::MAX;
        self.cached_action = None;
        self.cached_sidebar = None;
        self.last_hud_tick = 0;
    }

    pub fn effective_sort(&self, prefs: Prefs) -> MaterialSort {
        self.sort_override.unwrap_or(prefs.material_sort)
    }

    pub fn effective_hud(&self, prefs: Prefs) -> u32 {
        self.hud_mode_override.unwrap_or(prefs.hud_mode).min(3)
    }

    pub fn effective_hud_compact(&self, prefs: Prefs) -> bool {
        self.hud_compact_override.unwrap_or(prefs.hud_compact)
    }

    pub fn effective_holo_mode(&self, prefs: Prefs) -> HoloMode {
        self.holo_mode_override.unwrap_or(prefs.holo_mode)
    }

    pub fn effective_holo_placed(&self, prefs: Prefs) -> PlacedStyle {
        self.holo_placed_override.unwrap_or(prefs.holo_placed)
    }

    pub fn effective_holo_tint(&self, prefs: Prefs) -> TintMode {
        self.holo_tint_override.unwrap_or(prefs.holo_tint)
    }

    pub fn effective_holo_frame(&self, prefs: Prefs) -> FrameMode {
        self.holo_frame_override.unwrap_or(prefs.holo_frame)
    }

    /// Layer `Y` highlighted by the single guide ring when `layer_mode` is `All`.
    pub fn focus_y(&self) -> i32 {
        match self.layer_mode {
            LayerMode::Single(y) | LayerMode::Above(y) | LayerMode::Below(y) => y,
            LayerMode::Range(a, _) => a,
            LayerMode::All => self
                .progress
                .as_ref()
                .map(|p| p.y)
                .or(self.last_tracked_y)
                .or_else(|| self.plan.non_empty_y().map(|(lo, _)| lo))
                .unwrap_or(self.placement.origin[1]),
        }
    }

    pub fn effective_holo_alpha(&self, prefs: Prefs) -> u32 {
        self.holo_alpha_override
            .unwrap_or(prefs.holo_alpha)
            .clamp(12, 95)
    }

    /// Everything the hologram currently looks like, ready to be remembered.
    ///
    /// This lives on the session rather than on the store because the caller is already holding
    /// the session, which lives inside the store: asking the store for it would borrow the store
    /// twice and does not compile.
    pub fn holo_look(&self, uuid: u128, prefs: Prefs) -> crate::holo_save::HoloLook {
        crate::holo_save::HoloLook {
            uuid,
            mode: self.effective_holo_mode(prefs),
            placed: self.effective_holo_placed(prefs),
            tint: self.effective_holo_tint(prefs),
            frame: self.effective_holo_frame(prefs),
            alpha: self.effective_holo_alpha(prefs),
            radius: self.effective_holo_radius(prefs),
        }
        .clamped()
    }

    pub fn effective_holo_radius(&self, prefs: Prefs) -> u32 {
        self.holo_radius_override
            .unwrap_or(prefs.holo_radius)
            .clamp(16, 256)
    }

    /// Expanded-by-one AABB test: an edit on the placement shell also changes neighbour culling
    /// and boundary overlay faces, so it must invalidate the touching client sections.
    pub fn holo_touches(&self, pos: [i32; 3]) -> bool {
        if self.placement.in_bounds(pos) {
            return true;
        }
        let (lo, hi) = self.placement.bounds();
        (0..3).all(|i| {
            i64::from(pos[i]) >= i64::from(lo[i]) - 1
                && i64::from(pos[i]) <= i64::from(hi[i]) + 1
        })
    }

    pub fn mark_holo_pos(&mut self, pos: [i32; 3]) {
        if self.holo_dirty.contains(&pos) {
            return;
        }
        if self.holo_dirty.len() < MAX_DIRTY_POSITIONS {
            self.holo_dirty.push(pos);
        } else {
            self.holo_full = true;
        }
        self.holo_refresh = self.holo_refresh.wrapping_add(1);
    }

    pub fn holo_intersects_chunk(&self, chunk: [i32; 2]) -> bool {
        let (lo, hi) = self.placement.bounds();
        let cx0 = i64::from(chunk[0]).saturating_mul(16);
        let cz0 = i64::from(chunk[1]).saturating_mul(16);
        let (cx1, cz1) = (cx0.saturating_add(15), cz0.saturating_add(15));
        cx1 >= i64::from(lo[0])
            && cx0 <= i64::from(hi[0])
            && cz1 >= i64::from(lo[2])
            && cz0 <= i64::from(hi[2])
    }

    pub fn commit_holo_sent(&mut self, sent: &HoloSync, now: u64) {
        // Only consume the edit batch if no newer edit was queued after the snapshot.
        if sent.active && self.holo_refresh == sent.refresh {
            self.holo_full = false;
            self.holo_dirty.clear();
            self.holo_chunks.clear();
        }
        self.last_holo_sig = Some(holo_sig(sent));
        self.last_holo_flush_tick = now;
    }

    pub fn mark_holo_chunk(&mut self, chunk: [i32; 2]) {
        if self.holo_chunks.contains(&chunk) {
            return;
        }
        if self.holo_chunks.len() < MAX_DIRTY_CHUNKS {
            self.holo_chunks.push(chunk);
        } else {
            self.holo_full = true;
        }
        self.holo_refresh = self.holo_refresh.wrapping_add(1);
    }

    pub fn request_holo_full(&mut self) {
        self.holo_full = true;
        self.holo_dirty.clear();
        self.holo_chunks.clear();
        self.holo_refresh = self.holo_refresh.wrapping_add(1);
    }

    pub fn holo_pending(&self) -> bool {
        self.holo_full || !self.holo_dirty.is_empty() || !self.holo_chunks.is_empty()
    }

    /// Tiny bounded edit batch worth sending on the very next tick rather than at the 4-tick mark.
    pub fn holo_fast_flush(&self) -> bool {
        fast_holo_batch(self.holo_full, self.holo_dirty.len(), self.holo_chunks.len())
    }

    /// Personal clientbound snapshot. Callers send after dropping the `Store` lock and then
    /// call `commit_holo_sent` only when the transport accepted it.
    pub fn holo_sync(&self, prefs: Prefs) -> HoloSync {
        let p = &self.placement;
        let (layer_kind, layer_a, layer_b) = encode_layer(self.layer_mode);
        let mirror = match p.mirror {
            Mirror::None => 0,
            Mirror::LeftRight => 1,
            Mirror::FrontBack => 2,
        };
        HoloSync {
            active: true,
            file_name: p.file_name.clone(),
            dimension: self.dimension.clone(),
            source_hash: self.source_hash,
            load_id: self.load_id,
            origin: p.origin,
            rotation: p.rotation.quarter_turns(),
            mirror,
            layer_kind,
            layer_a,
            layer_b,
            holo_mode: self.effective_holo_mode(prefs) as u8,
            placed_mode: self.effective_holo_placed(prefs) as u8,
            tint_mode: self.effective_holo_tint(prefs) as u8,
            frame_mode: self.effective_holo_frame(prefs) as u8,
            easy_on: self.effective_easy_place(prefs),
            easy_hold: self.effective_easy_hold(prefs),
            easy_floating: prefs.easy_place_floating,
            easy_reach: prefs.auto_reach_tenths as u8,
            focus_y: self.focus_y(),
            alpha_override: self
                .holo_alpha_override
                .map_or(0, |v| v.clamp(12, 95) as u8),
            radius_override: self
                .holo_radius_override
                .map_or(0, |v| v.clamp(16, 256) as u16),
            refresh: self.holo_refresh,
            full: self.holo_full,
            dirty: self.holo_dirty.clone(),
            chunks: self.holo_chunks.clone(),
        }
    }

    pub fn scope(&self) -> schem_core::plan::Scope {
        self.plan.scope(self.layer_mode)
    }

    pub fn summary_for(&self, mode: LayerMode, sort: MaterialSort) -> GatherSummary {
        let scope = self.plan.scope(mode);
        plan::gather(
            &scope.items,
            &self.carried,
            &|id| self.items.stack_of(id),
            sort,
        )
    }

    pub fn summary(&self, sort: MaterialSort) -> GatherSummary {
        self.summary_for(self.layer_mode, sort)
    }

    /// Material scope shown beside live layer progress: normally `layer_mode`; in `All` mode the
    /// player can switch `[Items: All|Layer]` to gather only for the tracked `Y` layer.
    pub fn hud_material_mode(&self, tracked: Option<i32>) -> LayerMode {
        match (self.layer_mode, self.hud_items_layer, tracked) {
            (LayerMode::All, true, Some(y)) => LayerMode::Single(y),
            _ => self.layer_mode,
        }
    }

    /// World `Y` tracked by the live HUD: explicit for `Single`, else the player's feet Y clamped
    /// to the placement's non-empty span (or `None` when `All` spans many layers).
    pub fn tracked_y(&self, player_y: i32) -> Option<i32> {
        match self.layer_mode {
            LayerMode::Single(y) => Some(y),
            LayerMode::Range(a, b) if a.min(b) == a.max(b) => Some(a),
            LayerMode::All | LayerMode::Above(_) | LayerMode::Below(_) | LayerMode::Range(_, _) => {
                let (lo, hi) = self.plan.non_empty_y()?;
                let clamped = player_y.clamp(lo, hi);
                if self.layer_mode.contains(clamped) {
                    self.plan.nearest_non_empty(clamped)
                } else {
                    None
                }
            }
        }
    }

    /// O(1) progress update from an already-committed block change; never reads the level.
    pub fn on_block_changed(
        &mut self,
        states: &BlockStates<'_>,
        dimension: &str,
        pos: [i32; 3],
        old: GameState,
        new: GameState,
    ) {
        if dimension != self.dimension.as_str() || !self.placement.in_bounds(pos) {
            return;
        }
        self.inv_dirty = true;
        let Some(progress) = self.progress.as_mut() else {
            return;
        };
        if progress.revision != self.placement.revision || !progress.complete {
            return;
        }
        let target = match self.placement.wanted_ref(pos) {
            Some(r) => {
                let state = self.placement.palette_state(r);
                // Air and structure-void cells aren't part of the non-air layer `total`.
                if state.is_air() || state.is_void() {
                    return;
                }
                self.targets
                    .get(r.0)
                    .and_then(|p| p.get(r.1 as usize))
                    .copied()
                    .unwrap_or_default()
            }
            None => return,
        };
        let before = classify_with(states, target, false, Some(old));
        let after = classify_with(states, target, false, Some(new));
        if before != after {
            progress.bump(before, -1);
            progress.bump(after, 1);
        }
    }

    pub fn refresh_carried(&mut self, host: &dyn Host, player: PlayerRef) {
        let wanted = &self.plan.all().items;
        let counts = player.with_inventory(host, |inv| {
            let mut found: BTreeMap<String, u64> = BTreeMap::new();
            for (slot, stack) in inv.iter() {
                // Main inventory + hotbar (0..36) and offhand (40); armor (36..40) cannot place blocks.
                if slot >= 36 && slot != 40 {
                    continue;
                }
                let Some(id) = ItemIdLookup::item_id_of(host, stack.item()) else {
                    continue;
                };
                if wanted.contains_key(id) {
                    let entry = found.entry(id.to_string()).or_insert(0);
                    *entry = entry.saturating_add(u64::from(stack.count()));
                }
            }
            found
        });
        if let Some(counts) = counts
            && counts != self.carried
        {
            self.carried = counts;
            self.invalidate_hud();
        }
        self.inv_dirty = false;
    }

    pub fn to_saved(&self, uuid: u128) -> Option<SavedPlacement> {
        Some(SavedPlacement {
            uuid,
            dimension: self.dimension.clone(),
            file_name: self.placement.file_name.clone(),
            origin: self.placement.origin,
            rotation: self.placement.rotation,
            mirror: self.placement.mirror,
            layer_mode: self.layer_mode,
        })
    }
}

fn resolve_targets(host: &dyn Host, placement: &Placement) -> Vec<Vec<TargetState>> {
    placement
        .palettes()
        .iter()
        .map(|pal| pal.iter().map(|s| TargetState::resolve(host, s)).collect())
        .collect()
}

/// Cached per-palette item costs matching `LiveMapping` + `PlacementPlan::build`'s fluid filter.
/// Runs once per distinct palette entry on load / transform, never on the server tick hot path.
fn resolve_place_costs(
    host: &dyn Host,
    placement: &Placement,
    items: &ItemTable,
    include_fluids: bool,
) -> Vec<Vec<PlaceCost>> {
    placement
        .palettes()
        .iter()
        .map(|pal| {
            pal.iter()
                .map(|state| {
                    let per = u64::from(items_for_state(state));
                    if per == 0
                        || state.is_air()
                        || state.is_void()
                        || !fluid_carries_item(state)
                    {
                        return PlaceCost::from_mapped(&MappedState::Skip, None);
                    }
                    let fluid = plan::is_fluid_state(state);
                    if fluid && !include_fluids {
                        return PlaceCost::from_mapped(&MappedState::Skip, None);
                    }
                    match live_item_id(host, state) {
                        Some(id) => {
                            let key = items.key_of(&id).or_else(|| {
                                Identifier::parse(&id)
                                    .ok()
                                    .and_then(|ident| ItemIdLookup::item_key_of(host, &ident))
                            });
                            PlaceCost::from_mapped(&MappedState::Item { id, per, fluid }, key)
                        }
                        None => PlaceCost::from_mapped(&MappedState::Unresolved { per, fluid }, None),
                    }
                })
                .collect()
        })
        .collect()
}

#[derive(Default)]
pub struct Store {
    /// The local integrated-server owner, independent of payload negotiation.
    pub integrated_owner: Option<u128>,
    pub sessions: BTreeMap<u128, Session>,
    pub saved: BTreeMap<u128, SavedPlacement>,
    pub saved_loaded: bool,
    /// Each player's remembered hologram look, from `schem_planner.holo.tsv`.
    pub holo_saved: BTreeMap<u128, crate::holo_save::HoloLook>,
    /// Whether the hologram table has been read from disk yet this run.
    pub holo_loaded: bool,
    /// Whether the hologram table differs from the file and needs a write.
    pub holo_dirty: bool,
    /// The tick of the last hologram write, so a slider drag does not write every tick.
    pub last_holo_tick: u64,
    pub state_dirty: bool,
    pub last_edit_tick: u64,
    pub tick: u64,
    pub warned_unsupported_version: bool,
    pub next_load_id: u32,
    /// Players already sent the one unprompted welcome this run.
    ///
    /// Not persisted on purpose: it stops the message repeating within a session (a respawn, a
    /// dimension change, a rejoin), but a player who joins tomorrow and still has nothing loaded
    /// should see the hint again rather than never again.
    pub welcomed: std::collections::BTreeSet<u128>,
}

impl Store {
    pub fn lock<'a>(mutex: &'a std::sync::Mutex<Self>) -> std::sync::MutexGuard<'a, Self> {
        mutex.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    pub fn allocate_load_id(&mut self) -> u32 {
        self.next_load_id = self.next_load_id.wrapping_add(1).max(1);
        self.next_load_id
    }

    pub fn mark_saved(&mut self, uuid: u128, tick: u64) {
        let row = self.sessions.get(&uuid).and_then(|s| s.to_saved(uuid));
        match row {
            Some(row) => {
                self.saved.insert(uuid, row);
            }
            None => {
                self.saved.remove(&uuid);
            }
        }
        self.state_dirty = true;
        self.last_edit_tick = tick;
    }

    pub fn ensure_saved_loaded(&mut self, host: &dyn Host) {
        if self.saved_loaded {
            return;
        }
        self.saved_loaded = true;
        let path = state_file(host);
        let Ok(meta) = fs::symlink_metadata(&path) else {
            return;
        };
        if !meta.file_type().is_file() || meta.len() > plan::MAX_STATE_BYTES as u64 {
            return;
        }
        if let Ok(text) = fs::read_to_string(&path)
            && let Ok(rows) = plan::decode_state(&text)
        {
            self.saved = rows.into_iter().map(|r| (r.uuid, r)).collect();
        }
    }

    /// Atomic write (`.tmp` + rename), called at most on debounce, load/unload and shutdown.
    pub fn flush_saved(&mut self, host: &dyn Host) -> Result<(), String> {
        if !self.state_dirty {
            return Ok(());
        }
        let dir = schematics_dir(host);
        fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        let rows: Vec<SavedPlacement> = self.saved.values().cloned().collect();
        let encoded = plan::encode_state(&rows)?;
        let path = state_file(host);
        let tmp = dir.join("schem_planner.state.tsv.tmp");
        fs::write(&tmp, encoded.as_bytes()).map_err(|e| format!("write {}: {e}", tmp.display()))?;
        fs::rename(&tmp, &path).map_err(|e| format!("replace {}: {e}", path.display()))?;
        self.state_dirty = false;
        Ok(())
    }
}

impl Store {
    /// Read the hologram table once, from `schem_planner.holo.tsv`.
    ///
    /// A missing file, an oversized one, a symlink, or one this build cannot parse all leave the
    /// table empty: the hologram then follows Settings, which is the behaviour before this file
    /// existed. Loading never fails a join.
    pub fn ensure_holo_loaded(&mut self, host: &dyn Host) {
        if self.holo_loaded {
            return;
        }
        self.holo_loaded = true;
        let path = holo_file(host);
        let Ok(meta) = fs::symlink_metadata(&path) else {
            return;
        };
        if !meta.file_type().is_file() || meta.len() > crate::holo_save::MAX_HOLO_BYTES as u64 {
            return;
        }
        if let Ok(text) = fs::read_to_string(&path)
            && let Ok(looks) = crate::holo_save::decode(&text)
        {
            self.holo_saved = looks.into_iter().map(|look| (look.uuid, look)).collect();
        }
    }

    /// Write the hologram table, atomically, only when something changed.
    ///
    /// The `.tmp` + rename dance is the same one the placement state uses: a phone that is killed
    /// mid-write leaves the previous file whole rather than a truncated one.
    pub fn flush_holo(&mut self, host: &dyn Host) -> Result<(), String> {
        if !self.holo_dirty {
            return Ok(());
        }
        let dir = schematics_dir(host);
        fs::create_dir_all(&dir).map_err(|e| format!("create {}: {e}", dir.display()))?;
        let looks: Vec<crate::holo_save::HoloLook> = self.holo_saved.values().copied().collect();
        let encoded = crate::holo_save::encode(&looks).map_err(|e| e.to_string())?;
        let path = holo_file(host);
        let tmp = dir.join("schem_planner.holo.tsv.tmp");
        fs::write(&tmp, encoded.as_bytes()).map_err(|e| format!("write {}: {e}", tmp.display()))?;
        fs::rename(&tmp, &path).map_err(|e| format!("replace {}: {e}", path.display()))?;
        self.holo_dirty = false;
        Ok(())
    }

    /// Remember `look` for `uuid`, marking the file for a later write.
    ///
    /// Only a change marks the file dirty, so opening a panel that changes nothing costs no write.
    pub fn remember_holo(&mut self, uuid: u128, look: crate::holo_save::HoloLook) {
        let look = crate::holo_save::HoloLook { uuid, ..look };
        if self.holo_saved.get(&uuid) != Some(&look) {
            self.holo_saved.insert(uuid, look);
            self.holo_dirty = true;
        }
    }
}

pub fn schematics_dir(host: &dyn Host) -> PathBuf {
    host.config_dir().join("schematics")
}

pub fn exports_dir(host: &dyn Host) -> PathBuf {
    schematics_dir(host).join("exports")
}

pub fn state_file(host: &dyn Host) -> PathBuf {
    schematics_dir(host).join(STATE_FILE)
}

/// Where a player's hologram look lives.
pub fn holo_file(host: &dyn Host) -> PathBuf {
    schematics_dir(host).join(HOLO_FILE)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub size: u64,
}

/// Non-recursive, symlink-free listing of `config/schematics`, capped for chat pagination.
pub fn list_files(dir: &Path) -> Vec<FileEntry> {
    const MAX_LISTED: usize = 2_000;
    let Ok(read) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for entry in read.flatten() {
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if !ft.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        if plan::check_file_query(&name).is_err() {
            continue;
        }
        let lower = name.to_ascii_lowercase();
        if !schem_core::formats::EXTENSIONS
            .iter()
            .any(|ext| lower.ends_with(ext))
        {
            continue;
        }
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        out.push(FileEntry { name, size });
    }
    out.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then(a.name.cmp(&b.name))
    });
    out.truncate(MAX_LISTED);
    out
}

/// Reads one validated file name inside `dir`, refusing symlinks and oversized inputs before
/// allocating the buffer. Compressed bytes go to `schem_core::formats::load_pure`.
pub fn read_schematic_file(dir: &Path, name: &str) -> Result<Vec<u8>, String> {
    plan::check_file_query(name)?;
    if name.contains(['/', '\\']) {
        return Err("file name must not contain path separators".into());
    }
    let path = dir.join(name);
    let meta = fs::symlink_metadata(&path).map_err(|_| "not found".to_string())?;
    if !meta.file_type().is_file() {
        return Err("not a regular file".into());
    }
    let max = plan::DEFAULT_MAX_FILE_BYTES as u64;
    if meta.len() > max {
        return Err(format!("larger than {} MiB", max >> 20));
    }
    fs::read(&path).map_err(|e| format!("read failed: {e}"))
}

/// Hash of everything except the coalesced `dirty` / `chunks` / `full` flush payload and counter.
pub fn holo_sig(msg: &HoloSync) -> u64 {
    let mix = |acc: u64, bytes: &[u8]| {
        let v = fnv1a64(bytes);
        (acc ^ v).wrapping_mul(0x9e37_79b9_7f4a_7c15).rotate_left(13)
    };
    let mut h = mix(0xcbf2_9ce4_8422_2325, msg.file_name.as_bytes());
    h = mix(h, msg.dimension.as_bytes());
    h = mix(h, &msg.source_hash.to_le_bytes());
    h = mix(h, &msg.load_id.to_le_bytes());
    for &v in &msg.origin {
        h = mix(h, &v.to_le_bytes());
    }
    h = mix(h, &msg.layer_a.to_le_bytes());
    h = mix(h, &msg.layer_b.to_le_bytes());
    h = mix(
        h,
        &[
            msg.rotation,
            msg.mirror,
            msg.layer_kind,
            msg.holo_mode,
            msg.placed_mode,
            msg.tint_mode,
            msg.frame_mode,
            msg.alpha_override,
            msg.easy_reach,
            u8::from(msg.easy_on),
            u8::from(msg.easy_hold),
            u8::from(msg.active),
        ],
    );
    let h = mix(h, &msg.focus_y.to_le_bytes());
    mix(h, &msg.radius_override.to_le_bytes())
}

fn signature(text: &str) -> u64 {
    // FNV-1a over the rendered English fallback / scalar summary; enough to skip no-op sends.
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    for b in text.as_bytes() {
        h ^= u64::from(*b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

/// Pure predicate for next-tick hologram edit flushes (small block-edit batches only; full
/// refreshes, chunk-load batches and large explosions keep the 4-tick coalescing window).
pub fn fast_holo_batch(full: bool, dirty: usize, chunks: usize) -> bool {
    !full && chunks == 0 && dirty > 0 && dirty <= FAST_HOLO_DIRTY_MAX
}

pub fn progress_pct(p: &LayerProgress) -> u64 {
    // `u64::MAX.saturating_mul(100) / u64::MAX` would collapse to 1%; widening `u64 * 100` to
    // `u128` cannot overflow, and an empty probe counts as complete (100%).
    (u128::from(p.placed) * 100)
        .checked_div(u128::from(p.total))
        .map_or(100, |pct| u64::try_from(pct.min(100)).unwrap_or(100))
}

/// Compact auto-placer status `(label, color, signature)` when enabled, paused or recently active.
pub fn auto_hud_status(session: &Session, now: u64) -> Option<(Text, &'static str, String)> {
    let recent = session.auto.last_placed_tick > 0
        && now.saturating_sub(session.auto.last_placed_tick) < 100;
    if !session.auto.enabled
        && session.auto.pause.is_none()
        && session.auto.mining.is_none()
        && !recent
    {
        return None;
    }
    let fresh_place = now.saturating_sub(session.auto.last_placed_tick) < 2;
    if let Some(pause) = session
        .auto
        .pause
        .filter(|_| !session.auto.enabled || !fresh_place)
    {
        let item = session
            .auto
            .pause_item
            .as_deref()
            .map(|id| session.items.name_of(id));
        let raw_item = session.auto.pause_item.clone().unwrap_or_default();
        return Some((
            auto_pause_short(pause, item.as_deref()),
            YELLOW,
            format!("p:{}:{raw_item}", pause.code()),
        ));
    }
    if session.auto.enabled {
        if let Some(mine) = &session.auto.mining {
            let pct = mine.percent();
            let stage = crate::auto_core::crack_stage(mine.progress_micro);
            return Some((
                tr1("sidebar.auto_mining", "Mine %s%%", s(pct)),
                GOLD,
                format!("mine:{:?}:{pct}:{stage}", mine.pos),
            ));
        }
        Some((
            tr1("sidebar.auto_on", "On +%s", s(session.auto.placed_total)),
            GREEN,
            format!("on:{}", session.auto.placed_total),
        ))
    } else {
        Some((
            tr1("sidebar.auto_idle", "Idle +%s", s(session.auto.placed_total)),
            GRAY,
            format!("idle:{}", session.auto.placed_total),
        ))
    }
}

/// Plain `have/total` for phone sidebars: both numbers mean the same thing as layer progress
/// (`placed/total`), never mixing carried with remaining (`10/36`) or `39×64+34` stack math.
fn hud_item_value(row: &plan::GatherRow) -> (&'static str, String) {
    if row.to_gather == 0 {
        (GREEN, format!("{} ✓", row.total))
    } else {
        let have = row.carried.min(row.total);
        (
            if have > 0 { YELLOW } else { WHITE },
            format!("{have}/{}", row.total),
        )
    }
}

#[allow(clippy::too_many_lines)]
pub fn update_hud(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    session: &mut Session,
    prefs: Prefs,
    now: u64,
    force: bool,
) {
    let mode = session.effective_hud(prefs);
    if mode == 0 || !prefs.enabled {
        if session.sidebar_shown {
            let _ = player.set_sidebar(host, None);
            session.sidebar_shown = false;
        }
        return;
    }
    if !force && now.saturating_sub(session.last_hud_tick) < HUD_MIN_INTERVAL {
        return;
    }

    let read_host: &dyn Host = host;
    let player_dim = player
        .dimension(read_host)
        .map(|id| id.as_str().to_string());
    let same_dim = player_dim.as_deref() == Some(session.dimension.as_str());
    let player_pos = player
        .entity()
        .position(read_host)
        .map(|[x, y, z]| [x.floor() as i32, y.floor() as i32, z.floor() as i32]);

    if session.inv_dirty || force {
        session.refresh_carried(read_host, player);
    }

    let tracked = if same_dim {
        player_pos.and_then(|p| session.tracked_y(p[1]))
    } else {
        None
    };
    session.last_tracked_y = tracked;
    if same_dim
        && let Some(y) = tracked
    {
        let stale = session
            .progress
            .as_ref()
            .is_none_or(|p| p.y != y || p.revision != session.placement.revision);
        if stale
            && let Some(level) = player.level(read_host)
        {
            session.progress = Some(scan_layer(
                read_host,
                level,
                &session.placement,
                &session.targets,
                y,
            ));
            session.invalidate_hud();
        }
    } else if !same_dim {
        session.progress = None;
    }

    let compact = session.effective_hud_compact(prefs);
    let sort = session.effective_sort(prefs);
    let mat_mode = session.hud_material_mode(tracked);
    let summary = session.summary_for(mat_mode, sort);
    let complete_progress = session
        .progress
        .as_ref()
        .filter(|p| same_dim && p.complete);
    // Action bar's item pair follows the displayed layer itself, never an unlabeled whole-build row.
    let layer_summary = complete_progress.and_then(|p| {
        (mat_mode != LayerMode::Single(p.y))
            .then(|| session.summary_for(LayerMode::Single(p.y), sort))
    });
    let bar_summary = layer_summary.as_ref().unwrap_or(&summary);
    let (name_cap, item_cap) = sidebar_width_caps(compact);
    let name = truncate_chars(&session.placement.file_name, name_cap);
    let top = bar_summary.rows.first();
    let auto_status = auto_hud_status(session, now);

    let (base_action, mut action_plain) = if let Some(p) = complete_progress {
        let (item_name, have, total) = top.map_or_else(
            || ("-".to_string(), 0, 0),
            |r| {
                (
                    truncate_chars(&session.items.name_of(&r.item), if compact { 10 } else { 14 }),
                    r.carried.min(r.total),
                    r.total,
                )
            },
        );
        let plain = format!(
            "Y={} {}/{} {} {}/{}",
            p.y, p.placed, p.total, item_name, have, total
        );
        let line = tr6(
            "actionbar",
            "Y=%s %s/%s | %s %s/%s",
            s(p.y),
            s(p.placed),
            s(p.total),
            s(&item_name),
            s(have),
            s(total),
        );
        (
            colored(line, if p.placed >= p.total { GREEN } else { YELLOW }),
            plain,
        )
    } else {
        let (item_name, have, total) = top.map_or_else(
            || ("-".to_string(), 0, 0),
            |r| {
                (
                    truncate_chars(&session.items.name_of(&r.item), if compact { 10 } else { 14 }),
                    r.carried.min(r.total),
                    r.total,
                )
            },
        );
        let plain = format!(
            "{:?} need {} sh {} {} {}/{}",
            mat_mode,
            summary.to_gather_units,
            summary.remaining_shulker_boxes,
            item_name,
            have,
            total
        );
        let line = tr6(
            "actionbar_scope",
            "%s: need %s (%s sh) | %s %s/%s",
            short_layer_label(mat_mode),
            s(summary.to_gather_units),
            s(summary.remaining_shulker_boxes),
            s(&item_name),
            s(have),
            s(total),
        );
        (
            colored(line, if summary.to_gather_units == 0 { GREEN } else { AQUA }),
            plain,
        )
    };
    let action = if let Some((auto_text, auto_color, auto_sig)) = &auto_status {
        action_plain.push_str(&format!(" | auto:{auto_sig}"));
        base_action.append(colored(
            tr1("actionbar_auto_suffix", " | Auto: %s", auto_text.clone()),
            auto_color,
        ))
    } else {
        base_action
    };
    session.cached_action = Some(action);

    let want_sidebar = mode == 1 || mode == 3;
    let want_action = mode == 2 || mode == 3;

    let (mk, ma, mb) = encode_layer(mat_mode);
    let prog_sig = complete_progress.map_or_else(
        || {
            session
                .progress
                .as_ref()
                .filter(|_| same_dim)
                .map_or_else(|| "-".to_string(), |p| format!("part:{}:{}", p.y, p.placed))
        },
        |p| format!("full:{}:{}:{}", p.y, p.placed, p.total),
    );
    let auto_sig = auto_status.as_ref().map_or("", |(_, _, sg)| sg.as_str());
    let mut sig = signature(&action_plain);
    if want_sidebar {
        sig ^= signature(&format!(
            "{}:{compact}:{same_dim}:{}:{mk}:{ma}:{mb}:{prog_sig}:{}:{}:{}:{}:{auto_sig}",
            session.placement.revision,
            u8::from(session.hud_items_layer),
            summary.useful_carried_units,
            summary.total_units,
            summary.to_gather_units,
            summary.remaining_shulker_boxes,
        ));
        for r in summary.rows.iter().take(prefs.hud_lines + 1) {
            sig = sig.wrapping_mul(31).wrapping_add(signature(&format!(
                "{}:{}:{}:{}",
                r.item, r.carried, r.total, r.to_gather
            )));
        }
    }

    let mut lines: Vec<SidebarLine> = Vec::new();
    let mut title = tr1("sidebar.title", "Schem: %s", s(name));
    if want_sidebar {
        if !same_dim {
            lines.push(SidebarLine {
                text: colored(tr0("sidebar.other_dim", "Placement dimension"), GRAY),
                value: Some(s(short_dim(&session.dimension))),
            });
        }
        match (same_dim, session.progress.as_ref()) {
            (true, Some(p)) if p.complete => {
                let pct = progress_pct(p);
                let color = if pct == 100 { GREEN } else if p.wrong > 0 { RED } else { AQUA };
                let val = colored(s(format!("{}/{} {pct}%", p.placed, p.total)), color);
                if compact {
                    lines.push(SidebarLine {
                        text: tr1("sidebar.layer_y", "Y=%s", s(p.y)),
                        value: Some(val),
                    });
                } else {
                    lines.push(SidebarLine {
                        text: tr0("sidebar.layer", "Layer"),
                        value: Some(s(format!("Y={}", p.y))),
                    });
                    lines.push(SidebarLine {
                        text: tr0("sidebar.placed", "Placed"),
                        value: Some(val),
                    });
                }
            }
            (true, Some(p)) => {
                lines.push(SidebarLine {
                    text: tr1("sidebar.layer_y", "Y=%s", s(p.y)),
                    value: Some(colored(s(format!("+{}", p.placed)), YELLOW)),
                });
                if !compact {
                    lines.push(SidebarLine {
                        text: colored(tr0("sidebar.partial", "Large layer: live delta"), YELLOW),
                        value: None,
                    });
                }
            }
            _ => {}
        }

        // One plain summary row: `Need` (with `· N sh` when whole shulkers remain, naming the scope
        // only when it differs from the tracked layer) -> units still to gather. Full mode keeps an
        // explicit `Scope` row above it. No second `have/total` fraction next to layer progress.
        let shulk = summary.remaining_shulker_boxes;
        let left = summary.to_gather_units;
        let same_layer_scope =
            complete_progress.is_some_and(|p| mat_mode == LayerMode::Single(p.y));
        if !compact {
            lines.push(SidebarLine {
                text: tr0("sidebar.scope", "Scope"),
                value: Some(layer_label(mat_mode)),
            });
        }
        let need_text = if compact && !same_layer_scope {
            if shulk > 0 {
                tr2(
                    "sidebar.need_scope_shulk",
                    "Need %s · %s sh",
                    short_layer_label(mat_mode),
                    s(shulk),
                )
            } else {
                tr1("sidebar.need_scope", "Need: %s", short_layer_label(mat_mode))
            }
        } else if shulk > 0 {
            tr1("sidebar.need_shulk", "Need · %s sh", s(shulk))
        } else {
            tr0("sidebar.need", "Need")
        };
        lines.push(SidebarLine {
            text: need_text,
            value: Some(colored(
                if left == 0 { s("0 ✓") } else { s(left) },
                if left == 0 { GREEN } else { GOLD },
            )),
        });
        if let Some((auto_text, auto_color, _)) = &auto_status {
            lines.push(SidebarLine {
                text: tr0("sidebar.auto", "Auto"),
                value: Some(colored(auto_text.clone(), auto_color)),
            });
        }

        let slots_left = 15usize.saturating_sub(lines.len());
        let budget = prefs.hud_lines.clamp(1, 9).min(slots_left);
        for (shown, r) in summary.rows.iter().enumerate() {
            if lines.len() >= 15 {
                break;
            }
            if shown >= budget {
                let more = summary.rows.len().saturating_sub(shown);
                if more > 0 && lines.len() < 15 {
                    let more_text = if compact {
                        tr1("sidebar.more_short", "+%s more", s(more))
                    } else {
                        tr1("sidebar.more", "+%s more (/schem materials)", s(more))
                    };
                    lines.push(SidebarLine {
                        text: colored(more_text, GRAY),
                        value: None,
                    });
                }
                break;
            }
            let label = truncate_chars(&session.items.name_of(&r.item), item_cap);
            let (color, value) = hud_item_value(r);
            lines.push(SidebarLine {
                text: s(label),
                value: Some(colored(s(value), color)),
            });
        }
        if summary.rows.is_empty() && lines.len() < 15 {
            lines.push(SidebarLine {
                text: colored(tr0("sidebar.done", "All gathered in scope"), GREEN),
                value: None,
            });
        }
        lines.truncate(15);
        title = colored(title, GOLD);
    }

    // Reads complete: now borrow `host` mutably for message delivery.
    let elapsed = now.saturating_sub(session.last_hud_tick);
    let sidebar_changed = sig != session.last_sidebar_sig;
    if want_sidebar
        && let Some(sidebar) = (force || sidebar_changed || !session.sidebar_shown || elapsed >= SIDEBAR_KEEPALIVE)
            .then(|| Sidebar {
                title: title.clone(),
                lines: lines.clone(),
            })
        && player.set_sidebar(host, Some(sidebar.clone())).is_ok()
    {
        session.sidebar_shown = true;
        session.last_sidebar_sig = sig;
        session.cached_sidebar = Some(sidebar);
    } else if !want_sidebar && session.sidebar_shown {
        let _ = player.set_sidebar(host, None);
        session.sidebar_shown = false;
        session.cached_sidebar = None;
    }

    if want_action
        && (force || sidebar_changed || now.saturating_sub(session.last_action_tick) >= ACTIONBAR_KEEPALIVE)
        && let Some(line) = session.cached_action.clone()
        && player.action_bar(host, line).is_ok()
    {
        session.last_action_tick = now;
    }
    session.last_hud_tick = now;
}

pub fn short_dim(dimension: &str) -> String {
    dimension.strip_prefix("minecraft:").unwrap_or(dimension).to_string()
}

pub fn verify_line(session: &Session) -> Text {
    match session.progress.as_ref() {
        Some(p) if p.complete => {
            let pct = progress_pct(p);
            tr5(
                "msg.verify_progress",
                "Layer Y=%s: %s/%s placed (%s%%), %s left.",
                s(p.y),
                s(p.placed),
                s(p.total),
                s(pct),
                s(p.total.saturating_sub(p.placed)),
            )
        }
        Some(p) => tr2(
            "msg.verify_capped",
            "Layer Y=%s has more than %s non-air cells; live count continues incrementally from block changes.",
            s(p.y),
            s(MAX_LAYER_PROBE),
        ),
        None => tr1(
            "msg.verify_no_layer",
            "Switch to Single layer (/schem layer here) and stand in %s to check placed blocks.",
            s(&session.dimension),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use schem_core::schematic::{BlockState, Metadata, Region, Schematic};
    use schem_core::transform::{Mirror, Rotation};

    fn sample_placement() -> Placement {
        let region = Region::from_fn("main", [0, 0, 0], [2, 2, 1], |[x, y, _]| {
            if y == 0 {
                BlockState::new("minecraft:stone", &[])
            } else if x == 0 {
                BlockState::new("minecraft:air", &[])
            } else {
                BlockState::new("minecraft:oak_slab", &[("type", "bottom")])
            }
        });
        let schem = Schematic {
            version: 7,
            data_version: 4671,
            metadata: Metadata::default(),
            regions: vec![region],
        };
        Placement::placed("demo.litematic".into(), schem, [10, 64, -4], Rotation::Clockwise90, Mirror::LeftRight)
            .expect("fits world")
    }

    #[test]
    fn only_a_water_source_asks_for_a_bucket() {
        // A8: the phone reported "Water Bucket 0/1578". A pond is one source and hundreds of
        // flowing cells; only the source carries an item.
        let source = BlockState::new("minecraft:water", &[("level", "0")]);
        let flowing = BlockState::new("minecraft:water", &[("level", "7")]);
        let still_lava = BlockState::new("minecraft:lava", &[("level", "0")]);
        let flowing_lava = BlockState::new("minecraft:lava", &[("level", "3")]);
        let column = BlockState::new("minecraft:bubble_column", &[("drag", "false")]);
        let stone = BlockState::new("minecraft:stone", &[]);
        assert!(fluid_carries_item(&source));
        assert!(!fluid_carries_item(&flowing));
        assert!(fluid_carries_item(&still_lava));
        assert!(!fluid_carries_item(&flowing_lava));
        assert!(!fluid_carries_item(&column));
        // Anything that is not a fluid is untouched by the rule.
        assert!(fluid_carries_item(&stone));
    }

    #[test]
    fn layer_cell_count_follows_world_transform() {
        let p = sample_placement();
        let (lo, hi) = p.bounds();
        let mut sum = 0;
        for y in lo[1]..=hi[1] {
            sum += count_layer_cells(&p, y);
        }
        assert_eq!(sum, 3, "two stone + one slab; air cell excluded");
        assert_eq!(count_layer_cells(&p, hi[1] + 1), 0);
    }

    #[test]
    fn progress_delta_saturates_at_zero() {
        let mut p = LayerProgress {
            y: 64,
            revision: 1,
            total: 2,
            placed: 0,
            missing: 2,
            wrong: 0,
            unknown: 0,
            complete: true,
        };
        p.bump(CellStatus::Placed, -1);
        assert_eq!(p.placed, 0);
        p.bump(CellStatus::Missing, -1);
        p.bump(CellStatus::Placed, 1);
        assert_eq!((p.placed, p.missing), (1, 1));
        assert_eq!(progress_pct(&p), 50);
        p.total = 0;
        assert_eq!(progress_pct(&p), 100, "zero-total probe counts as complete");
        p.total = u64::MAX;
        p.placed = u64::MAX;
        assert_eq!(progress_pct(&p), 100, "saturating numerator cannot wrap");
    }

    #[test]
    fn offline_session_plan_and_saved_row_roundtrip() {
        // Exercise Store + PlacementPlan + SavedPlacement without a game host via OfflineMapping.
        let p = sample_placement();
        let plan = PlacementPlan::build(&p, &plan::OfflineMapping, true);
        assert_eq!(plan.all().blocks, 3);
        assert_eq!(plan.all().items.get("minecraft:stone"), Some(&2));
        let summary = plan::gather(
            &plan.all().items,
            &BTreeMap::from([("minecraft:stone".to_string(), 1u64)]),
            &|_| 64,
            MaterialSort::ToGather,
        );
        assert_eq!(summary.useful_carried_units, 1);
        assert_eq!(summary.to_gather_units, 2);
        let saved = SavedPlacement {
            uuid: 7,
            dimension: "minecraft:overworld".into(),
            file_name: p.file_name.clone(),
            origin: p.origin,
            rotation: p.rotation,
            mirror: p.mirror,
            layer_mode: LayerMode::Single(64),
        };
        let encoded = plan::encode_state(std::slice::from_ref(&saved)).unwrap();
        assert_eq!(plan::decode_state(&encoded).unwrap(), vec![saved]);
    }

    #[test]
    fn holo_prefs_signature_tracks_only_render_fields() {
        let base = Prefs::default();
        let sig = base.holo_render_sig();
        assert_eq!(sig, base.holo_render_sig());
        let moved = Prefs { holo_radius: 128, holo_max_models: 8_192, ..base };
        assert_eq!(moved.holo_render_sig(), sig, "radius / frame caps need no section rebuild");
        let alpha = Prefs { holo_alpha: base.holo_alpha + 5, ..base };
        assert_ne!(alpha.holo_render_sig(), sig);
        let colors = Prefs {
            holo_colors: HoloColors { missing: 0x0012_3456, ..base.holo_colors },
            ..base
        };
        assert_ne!(colors.holo_render_sig(), sig);
        let tint = Prefs { holo_tint: TintMode::Full, ..base };
        assert_ne!(tint.holo_render_sig(), sig, "tint changes cached shell faces");
        assert!((12..=95).contains(&base.holo_alpha));
        assert_eq!(base.holo_overlay_alpha, DEFAULT_HOLO_OVERLAY_ALPHA);
        assert_eq!(base.holo_overlay_alpha, 35);
    }

    #[test]
    fn holo_sig_is_stable_and_sensitive_to_geometry_and_display() {
        let mut msg = HoloSync::cleared("minecraft:overworld".into(), 1);
        msg.active = true;
        msg.file_name = "demo.litematic".into();
        let a = holo_sig(&msg);
        let mut flushed = msg.clone();
        flushed.full = true;
        flushed.refresh = 99;
        flushed.dirty.push([1, 64, 2]);
        flushed.chunks.push([0, 0]);
        assert_eq!(holo_sig(&flushed), a, "flush-only fields must not resend forever");
        flushed.layer_kind = 1;
        flushed.layer_a = 64;
        flushed.layer_b = 64;
        assert_ne!(holo_sig(&flushed), a);
        let mut other = msg.clone();
        other.origin[2] = -9;
        assert_ne!(holo_sig(&other), a);
    }

    #[test]
    fn dirty_queue_bounds_degrade_to_full_refresh() {
        let mut dirty = Vec::new();
        let mut full = false;
        for x in 0..(MAX_DIRTY_POSITIONS + 5) {
            let pos = [x as i32, 64, 0];
            if dirty.contains(&pos) {
                continue;
            }
            if dirty.len() < MAX_DIRTY_POSITIONS {
                dirty.push(pos);
            } else {
                full = true;
            }
        }
        assert_eq!(dirty.len(), MAX_DIRTY_POSITIONS);
        assert!(full);
    }

    #[test]
    fn replace_wrong_defaults_on_and_fast_holo_flush_is_bounded() {
        let prefs = Prefs::default();
        assert!(prefs.auto_replace_wrong, "Settings default: replace wrong blocks ON");
        assert!(!AutoState::default().enabled, "auto-place itself still starts OFF per player");
        assert!(AutoState::default().mining.is_none());

        assert!(!fast_holo_batch(false, 0, 0));
        assert!(fast_holo_batch(false, 1, 0));
        assert!(fast_holo_batch(false, FAST_HOLO_DIRTY_MAX, 0));
        assert!(!fast_holo_batch(false, FAST_HOLO_DIRTY_MAX + 1, 0));
        assert!(!fast_holo_batch(true, 1, 0), "full refreshes stay on the 4-tick cadence");
        assert!(!fast_holo_batch(false, 1, 1), "chunk batches stay coalesced");
    }

    #[test]
    fn v036_defaults_start_easy_and_hold_on_with_four_plain_hud_rows() {
        let prefs = Prefs::default();
        assert!(prefs.easy_place_default, "Easy Place starts ON out of the box");
        assert!(prefs.easy_place_hold);
        assert_eq!(prefs.hud_lines, 4, "short default material list on phones");
        assert!(!AutoState::default().enabled, "hands-free Auto still starts OFF");

        let mut easy = crate::easy_core::EasyState::default();
        assert!(easy.effective(prefs.easy_place_allow, prefs.easy_place_default));
        assert!(easy.hold(prefs.easy_place_hold));
        easy.enabled_override = Some(false);
        easy.hold_override = Some(false);
        assert!(
            !easy.effective(prefs.easy_place_allow, prefs.easy_place_default),
            "per-session opt-out wins"
        );
        assert!(!easy.hold(prefs.easy_place_hold));
        easy.enabled_override = None;
        easy.hold_override = None;
        let blocked = Prefs {
            easy_place_allow: false,
            easy_place_hold: false,
            ..prefs
        };
        assert!(
            !easy.effective(blocked.easy_place_allow, blocked.easy_place_default),
            "policy gate still wins"
        );
        assert!(!easy.hold(blocked.easy_place_hold));
    }

    #[test]
    fn hud_item_value_shows_have_over_total_never_have_over_remaining() {
        let needed = BTreeMap::from([("minecraft:stone".to_string(), 46u64)]);
        for (carried, expected_color, expected) in [
            (0u64, WHITE, "0/46"),
            (10, YELLOW, "10/46"),
            (46, GREEN, "46 ✓"),
            (60, GREEN, "46 ✓"),
        ] {
            let summary = plan::gather(
                &needed,
                &BTreeMap::from([("minecraft:stone".to_string(), carried)]),
                &|_| 64,
                MaterialSort::ToGather,
            );
            let (color, value) = hud_item_value(&summary.rows[0]);
            assert_eq!(color, expected_color, "carried={carried}");
            assert_eq!(value, expected, "carried={carried}");
        }
    }

    #[test]
    fn phone_sidebar_width_caps_keep_centered_title_clear_of_touch_keys() {
        let (cn, ci) = sidebar_width_caps(true);
        let (fn_, fi) = sidebar_width_caps(false);
        assert!(cn < fn_ && ci < fi);
        assert!(cn <= 12 && ci <= 13, "compact box stays narrow beside top-right touch keys");
        assert!(fi <= 18);
    }

    #[test]
    fn short_names_and_paths_are_safe() {
        assert_eq!(short_item_id("minecraft:oak_slab"), "oak slab");
        assert_eq!(short_item_id("mymod:brick"), "mymod:brick");
        assert_eq!(short_dim("minecraft:the_nether"), "the_nether");
        assert!(read_schematic_file(Path::new("/nonexistent"), "../escape.litematic").is_err());
        assert!(read_schematic_file(Path::new("/nonexistent"), "a/b.litematic").is_err());
        let dir = std::env::temp_dir().join(format!("schem-planner-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("b.schem"), b"abc").unwrap();
        fs::write(dir.join("A.litematic"), b"hello").unwrap();
        fs::write(dir.join("notes.txt"), b"ignored").unwrap();
        let listed = list_files(&dir);
        assert_eq!(
            listed,
            vec![
                FileEntry { name: "A.litematic".into(), size: 5 },
                FileEntry { name: "b.schem".into(), size: 3 },
            ]
        );
        assert_eq!(read_schematic_file(&dir, "A.litematic").unwrap(), b"hello");
        let _ = fs::remove_dir_all(&dir);
    }
}

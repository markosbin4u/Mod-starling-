//! Opt-in, Survival-fair transactional auto-placer & wrong-block replacer (v0.3.3; `Missing`
//! single-cell pipeline shared with `easy_place`).
//!
//! This module is the **only** world / inventory writer in `schem_planner`:
//! - Auto-place is default OFF per player, never persisted, stopped on transform / unload / disable.
//! - Places `Missing` cells (air / replaceable grass / water) directly; with **Replace wrong**
//!   (Settings default ON, `/schem auto replace`) also fixes `Wrong` cells (red wrong block and
//!   orange wrong state) using real carried items even when the main hand is empty.
//! - Fair replacement never instant-breaks Survival stone/wood: one target at a time accumulates
//!   vanilla `player.destroy_progress` per server tick (tool, efficiency, effects, water, ground,
//!   harvest hooks), shows crack stages `0..=9`, respects `block_interaction_range`, world border,
//!   `break_canceled` and `place_canceled`, and refuses block entities and unbreakable states.
//! - When Survival loot requires a correct tool (`requires_correct_tool`), keeps the held slot if
//!   it harvests, else temporarily selects the first harvesting hotbar slot `0..=8` (restoring it
//!   afterwards unless the player switched slots themselves), or pauses with `NeedsTool` instead of
//!   destroying drops. Creative breaks respect vanilla's 5-tick break delay.
//! - After `player.destroy_block(pos, into_inventory = true)` removes the wrong block (vanilla loot,
//!   tool wear, exhaustion, stats; drops kept in inventory / overflow at feet), re-fits neighbour
//!   shapes, re-reads inventory (drops included) and places in one `host.transaction` staging
//!   `player.place_block` + pristine stack decrements (+ deferred sound / Used stat).
//! - Consumes only pristine real inventory stacks (`0..36` main/hotbar and `40` offhand): no
//!   renamed / NBT / damaged / container stacks are touched. Creative (`has_infinite_materials`)
//!   still requires a real matching stack and never fabricates one.
//! - Bounded per tick: at most `MAX_AUTO_CANDIDATES` ranked cells, `MAX_AUTO_PROBES` world probes,
//!   one active dig, and `prefs.auto_burst` (`1..=4`) single-block transactions per pass. Every
//!   world probe / hook / break / transaction runs with `Store` unlocked, and committed cells mark
//!   only their touching hologram sections dirty (never `request_holo_full`).

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use mod_api::{
    BlockFace, BlockState as GameState, GameMode, Hand, Host, HostBlockStates, HostTransaction,
    ItemKey, ItemStack, LevelRef, PlayerRef, PlayerWorldRefusal, ServerHost, SoundSource, StatType,
    TransactionError,
};

use crate::{
    Shared,
    auto_core::{
        CellRank, Consumption, MAX_AUTO_CANDIDATES, MAX_AUTO_LAYERS, MAX_AUTO_PROBES, MineStep,
        MineTarget, PlaceCost, PlacePause, breaker_id, choose_tool_slot, creative_break_ready,
        effective_break_reach, face_from_offset, in_reach_box, plan_consumption, rank_cell,
        reach_blocks, rotating_window, usable_slot, within_border, within_break_reach, within_reach,
    },
    session::{CellStatus, Session, Store, TargetState, classify_with},
    text::{AQUA, GRAY, GREEN, YELLOW, auto_pause_label, colored, s, tr1},
};
use schem_core::BlockState as SchemState;
use schem_core::LayerMode;
use schem_core::plan::PlacementPlan;

/// Support offsets from target to clicked neighbour: floor first, sides, then ceiling.
const SUPPORT_OFFSETS: [[i32; 3]; 6] = [
    [0, -1, 0],
    [0, 0, -1],
    [0, 0, 1],
    [-1, 0, 0],
    [1, 0, 0],
    [0, 1, 0],
];

/// Bottom-up window of non-empty layers auto-place may work on (at most `max` layers).
/// Pure: tested without any host. `All` starts at `focus` so the active ring and placer agree;
/// `Below(y)` builds the lowest four layers immediately under `y` upward.
pub fn active_layers(plan: &PlacementPlan, mode: LayerMode, focus: i32, max: usize) -> Vec<i32> {
    if max == 0 {
        return Vec::new();
    }
    match mode {
        LayerMode::Single(y) => plan.layer(y).filter(|l| l.totals.blocks > 0).map(|_| vec![y]).unwrap_or_default(),
        LayerMode::Range(a, b) => collect_up(plan, a.min(b), a.max(b), max),
        LayerMode::Above(y) => collect_up(plan, y, i32::MAX, max),
        LayerMode::Below(y) => collect_down(plan, y, max),
        LayerMode::All => {
            let up = collect_up(plan, focus, i32::MAX, max);
            if up.is_empty() {
                // Standing above the whole build still starts from its lowest non-empty layers.
                collect_up(plan, i32::MIN, i32::MAX, max)
            } else {
                up
            }
        }
    }
}

fn collect_up(plan: &PlacementPlan, lo: i32, hi: i32, max: usize) -> Vec<i32> {
    plan.layers()
        .filter(|row| row.y >= lo && row.y <= hi && row.totals.blocks > 0)
        .take(max)
        .map(|row| row.y)
        .collect()
}

/// Lowest `max` non-empty layers `<= y` in bottom-up order, independent of gaps between layers.
fn collect_down(plan: &PlacementPlan, y: i32, max: usize) -> Vec<i32> {
    let mut out: Vec<i32> = plan
        .layers()
        .rev()
        .filter(|row| row.y <= y && row.totals.blocks > 0)
        .take(max)
        .map(|row| row.y)
        .collect();
    out.reverse();
    out
}

/// Companion cell written by `Block.setPlacedBy` for two-cell blocks (`None` for single-cell).
/// Pure helper: doors / tall plants grow `+Y`; beds grow along `facing`.
pub fn companion_pos(pos: [i32; 3], state: &SchemState) -> Option<[i32; 3]> {
    if state.prop("half") == Some("lower") {
        return Some([pos[0], pos[1].checked_add(1)?, pos[2]]);
    }
    if state.prop("part") == Some("foot") {
        let d = match state.prop("facing")? {
            "north" => [0, 0, -1],
            "south" => [0, 0, 1],
            "west" => [-1, 0, 0],
            "east" => [1, 0, 0],
            _ => return None,
        };
        return Some([
            pos[0].checked_add(d[0])?,
            pos[1],
            pos[2].checked_add(d[2])?,
        ]);
    }
    None
}

/// Whether the schematic cell at the companion position is this block's own upper half / bed head.
/// Anything else wanted there (a solid block, another door, or explicit air from region precedence)
/// conflicts with `Block.setPlacedBy` writing the companion cell.
pub fn companion_matches(base: &SchemState, comp: &SchemState) -> bool {
    if comp.name != base.name || comp.is_air() || comp.is_void() {
        return false;
    }
    if base.prop("half") == Some("lower") {
        return comp.prop("half") == Some("upper");
    }
    if base.prop("part") == Some("foot") {
        return comp.prop("part") == Some("head") && comp.prop("facing") == base.prop("facing");
    }
    false
}

/// A stack is consumable only when it matches `key` and carries no component patch or damage
/// override (no custom names, filled shulker/bundle NBT, enchantments or damaged tools).
pub fn pristine(stack: &ItemStack, key: ItemKey) -> bool {
    stack.item() == key
        && !stack.is_damaged()
        && stack
            .components()
            .is_none_or(|c| c.as_nbt().is_empty())
}

pub fn map_refusal(err: PlayerWorldRefusal) -> PlacePause {
    match err {
        PlayerWorldRefusal::Dead => PlacePause::NotAlive,
        PlayerWorldRefusal::OtherLevel => PlacePause::OtherDimension,
        PlayerWorldRefusal::OutOfWorld { .. } => PlacePause::WorldBorder,
        PlayerWorldRefusal::NotLoaded { .. } => PlacePause::Unloaded,
        PlayerWorldRefusal::Canceled => PlacePause::Vetoed,
        PlayerWorldRefusal::Fenced | PlayerWorldRefusal::PlacementChanged => PlacePause::Protected,
        PlayerWorldRefusal::InTransaction => PlacePause::UnsupportedBlock,
        PlayerWorldRefusal::Unchanged => PlacePause::Busy,
        PlayerWorldRefusal::Stale
        | PlayerWorldRefusal::Client
        | PlayerWorldRefusal::NoConnection
        | PlayerWorldRefusal::NegativeSequence { .. }
        | PlayerWorldRefusal::PositionNotSendable { .. }
        | PlayerWorldRefusal::UnknownState
        | PlayerWorldRefusal::StaleLevel => PlacePause::Busy,
        // `PlayerWorldRefusal` is `#[non_exhaustive]`: unknown future refusals roll back safely.
        _ => PlacePause::Busy,
    }
}

/// One prepared single-block placement; all host reads happen before entering the transaction,
/// then target state + inventory slots are re-verified inside the atomic closure.
struct Prepared {
    pos: [i32; 3],
    want_schem: SchemState,
    fitted: GameState,
    target: TargetState,
    support: [i32; 3],
    face: BlockFace,
    cost: PlaceCost,
    key: ItemKey,
    plan: Consumption,
    infinite: bool,
}

/// O(1)-per-candidate copy taken under `Store`, so **no** world write or `host.transaction`
/// ever runs while the session mutex is held (`block_changed` locks `Store` at commit).
pub(crate) struct Candidate {
    pub(crate) pos: [i32; 3],
    want: SchemState,
    pub(crate) target: TargetState,
    cost: PlaceCost,
    pub(crate) item_name: Option<String>,
    /// `setPlacedBy`'s second cell (door top / bed head / tall plant) is itself a wanted non-air cell.
    companion_conflict: bool,
}

/// Read-only placement context shared by auto-place's Missing loop and one-click Easy Place.
pub(crate) struct MissingCtx {
    pub(crate) eye: [f64; 3],
    pub(crate) reach: f64,
    pub(crate) border: Option<[f64; 4]>,
    pub(crate) infinite: bool,
    pub(crate) sound_on: bool,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct MissingPlaced {
    pub(crate) placed: bool,
    pub(crate) edited: Vec<[i32; 3]>,
}

struct PlanSnapshot {
    revision: u64,
    candidates: Vec<Candidate>,
    layer_rank: BTreeMap<i32, u8>,
    primary_left: Option<bool>,
    scope_has_blocks: bool,
    replace_wrong: bool,
    last_break_tick: u64,
    /// Active fair dig + O(1) copy of its target cell so completion places without re-locking `Store`.
    mining: Option<MineTarget>,
    mine_candidate: Option<Candidate>,
    /// Dig invalidated while taking the snapshot (layer / revision / toggle change): clear on host.
    cancelled_mine: Option<MineTarget>,
}

/// Per-run host facts copied once; keeps helper signatures small and borrow scopes explicit.
#[derive(Clone, Copy)]
struct HostCtx {
    level: LevelRef,
    eye: [f64; 3],
    reach: f64,
    break_reach: f64,
    border: Option<[f64; 4]>,
    infinite: bool,
    sound_on: bool,
    breaker: i32,
}

#[derive(Default)]
struct TickOutcome {
    placed: u32,
    /// Wrong blocks both broken and replaced with the wanted block (subset of `placed`).
    replaced: u32,
    /// Wrong blocks removed this pass (drives Creative's 5-tick break cooldown even if placement refused).
    broke: u32,
    /// Committed / broken cells (base + companion), capped by `2 * burst + 2`; deduped by `mark_holo_pos`.
    edited: Vec<[i32; 3]>,
    mine_next: Option<MineTarget>,
    mine_cleared: bool,
    pause: Option<(PlacePause, Option<String>)>,
}

/// Server tick entry point. `once = true` places at most one block immediately (`/schem place once`
/// or the `PlaceOnce` control) without requiring `auto.enabled`.
pub fn run(
    shared: &Arc<Shared>,
    host: &mut dyn ServerHost,
    player: PlayerRef,
    now: u64,
    once: bool,
) {
    // Phase 0: gate + snapshot under `Store` (arithmetic + player pose only, no level writes).
    let prefs = shared.prefs(host);
    let (reach_tenths, sound_on, burst, snap) = {
        let mut store = Store::lock(&shared.store);
        store.tick = store.tick.max(now);
        let Some(session) = store.sessions.get_mut(&player.uuid()) else {
            return;
        };
        if !prefs.enabled || !prefs.auto_place_allow {
            let stopped = if session.auto.enabled || session.auto.mining.is_some() {
                session.stop_auto()
            } else {
                None
            };
            drop(store);
            if let Some(mine) = stopped {
                clear_mining_host(host, player, mine);
            }
            return;
        }
        let replace_wrong = session.effective_replace_wrong(prefs);
        if once {
            session.auto.mark_run(now);
        } else if !session.auto.enabled
            || (session.auto.mining.is_none() && !session.auto.due(now, prefs.auto_interval))
        {
            // An active dig advances every server tick (real vanilla mining time); new placement
            // passes still wait `auto_interval`. Toggling Replace wrong off cancels any dig here.
            let cancelled = if session.auto.enabled && replace_wrong {
                None
            } else {
                session.cancel_mining()
            };
            drop(store);
            if let Some(mine) = cancelled {
                clear_mining_host(host, player, mine);
            }
            return;
        } else {
            // Claim this window now so re-entrant notices cannot double-fire in one tick.
            session.auto.mark_run(now);
        }
        let read: &dyn Host = host;
        let reach_tenths = prefs.auto_reach_tenths;
        let burst = if once {
            1
        } else {
            session.auto.burst(prefs.auto_burst) as u32
        };
        let sound_on = prefs.auto_sound;
        match build_snapshot(read, player, session, reach_tenths, prefs) {
            Ok(snap) => (reach_tenths, sound_on, burst, Ok(snap)),
            Err((pause, item, cancelled)) => {
                let announce = session.auto.record_pause(pause, item.clone(), now);
                session.invalidate_hud();
                (
                    reach_tenths,
                    sound_on,
                    burst,
                    Err((pause, item, announce && !once, cancelled)),
                )
            }
        }
    };
    // `Store` is released before every level read, inventory read, chat send, break and transaction.

    match snap {
        Ok(snap) => {
            let revision = snap.revision;
            if let Some(mine) = snap.cancelled_mine {
                clear_mining_host(host, player, mine);
            }
            let out = execute(
                host,
                player,
                &snap,
                burst,
                reach_blocks(reach_tenths),
                sound_on,
                now,
            );
            let mut store = Store::lock(&shared.store);
            let Some(session) = store.sessions.get_mut(&player.uuid()) else {
                return;
            };
            if session.placement.revision != revision {
                // Transform changed mid-step: never attribute writes to a moved placement.
                return;
            }
            if out.mine_cleared {
                session.auto.mining = None;
            }
            if let Some(mine) = out.mine_next {
                session.auto.mining = Some(mine);
            }
            if out.placed > 0 {
                session.auto.record_placed(out.placed as usize, now);
            }
            if out.replaced > 0 {
                session.auto.record_replaced(out.replaced as usize, now);
            } else if out.broke > 0 {
                session.auto.last_break_tick = now;
                session.auto.placed_last_pass = true;
            }
            if !out.edited.is_empty() {
                session.inv_dirty = true;
                // `block_changed` already queued in-bounds edits; this dedupes and also covers
                // companion cells without ever triggering a full-cache `bump_epoch` wipe.
                for &pos in &out.edited {
                    session.mark_holo_pos(pos);
                }
            }
            let mut chat = None;
            if let Some((pause, item)) = &out.pause {
                let announce = session.auto.record_pause(*pause, item.clone(), now);
                chat = Some((*pause, item.clone(), announce && !once));
            } else if out.placed > 0 || out.replaced > 0 || out.mine_next.is_some() {
                session.auto.pause = None;
                session.auto.pause_item = None;
            }
            session.invalidate_hud();
            drop(store);
            shared.mark_hud_dirty();
            if let Some((pause, item, true)) = chat {
                notify(host, player, pause, item.as_deref());
            }
        }
        Err((pause, item, announce, cancelled)) => {
            if let Some(mine) = cancelled {
                clear_mining_host(host, player, mine);
            }
            shared.mark_hud_dirty();
            if announce {
                notify(host, player, pause, item.as_deref());
            }
        }
    }
}

/// O(1) candidate copy from session tables (`wanted_ref` -> palette / target / `PlaceCost`).
pub(crate) fn candidate_for(session: &Session, pos: [i32; 3]) -> Option<Candidate> {
    let r = session.placement.wanted_ref(pos)?;
    let want = session.placement.palette_state(r);
    if want.is_air() || want.is_void() {
        return None;
    }
    let &target = session.targets.get(r.0)?.get(r.1 as usize)?;
    let cost = session.place_costs.get(r.0)?.get(r.1 as usize)?.clone();
    let item_name = cost.item_id().map(|id| session.items.name_of(id));
    let companion_conflict = companion_pos(pos, want).is_some_and(|comp| {
        session
            .placement
            .wanted(comp)
            .is_some_and(|cw| !cw.is_void() && !companion_matches(want, cw))
    });
    Some(Candidate {
        pos,
        want: want.clone(),
        target,
        cost,
        item_name,
        companion_conflict,
    })
}

/// Clear a dig's crack overlay and restore an auto-selected hotbar slot **only** if the player is
/// still holding that slot (manual hotbar input is never overridden). Always called lock-free.
pub(crate) fn clear_mining_host(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    mine: MineTarget,
) {
    if let Some(level) = player.level(host) {
        let _ = level.set_break_progress(host, breaker_id(player.uuid()), mine.pos, -1);
    }
    let restore = match (mine.tool_slot, mine.restore_slot) {
        (Some(tool), Some(prev)) if tool < 9 && prev < 9 => {
            let read: &dyn Host = &*host;
            (player.selected_slot(read) == Some(tool as usize)).then_some(prev as usize)
        }
        _ => None,
    };
    if let Some(prev) = restore {
        let _ = player.set_selected_slot(host, prev);
    }
}

fn build_snapshot(
    read: &dyn Host,
    player: PlayerRef,
    session: &mut Session,
    reach_tenths: u32,
    prefs: crate::session::Prefs,
) -> Result<PlanSnapshot, (PlacePause, Option<String>, Option<MineTarget>)> {
    let fail = |session: &mut Session, pause: PlacePause| {
        (pause, None, session.cancel_mining())
    };
    if player.dimension(read).map(|d| d.as_str().to_string()).as_deref()
        != Some(session.dimension.as_str())
    {
        return Err(fail(session, PlacePause::OtherDimension));
    }
    match player.game_mode(read) {
        Some(GameMode::Spectator) => return Err(fail(session, PlacePause::Spectator)),
        Some(GameMode::Adventure) => return Err(fail(session, PlacePause::MayNotBuild)),
        _ => {}
    }
    if player.is_spectator(read) == Some(true) {
        return Err(fail(session, PlacePause::Spectator));
    }
    if let Some(living) = read.living(player.entity())
        && living.health(read).is_some_and(|hp| hp <= 0.0)
    {
        return Err(fail(session, PlacePause::NotAlive));
    }
    if player.may_build(read) == Some(false) {
        return Err(fail(session, PlacePause::MayNotBuild));
    }
    let (Some(level), Some(eye), Some(feet)) = (
        player.level(read),
        player.entity().eye_position(read),
        player.entity().position(read),
    ) else {
        return Err(fail(session, PlacePause::Unloaded));
    };
    let view = player.entity().view_vector(read).unwrap_or([0.0, 0.0, 1.0]);
    let border = level.world_border(read);
    let feet_block = [feet[0].floor() as i32, feet[1].floor() as i32, feet[2].floor() as i32];
    let focus = match session.layer_mode {
        LayerMode::All => session
            .tracked_y(feet_block[1])
            .unwrap_or_else(|| session.focus_y()),
        _ => session.focus_y(),
    };
    let layers = active_layers(&session.plan, session.layer_mode, focus, MAX_AUTO_LAYERS);
    if layers.is_empty() {
        return Err(fail(session, PlacePause::LayerDone));
    }
    let layer_rank: BTreeMap<i32, u8> = layers
        .iter()
        .enumerate()
        .map(|(i, &y)| (y, i.min(255) as u8))
        .collect();
    let layer_set: BTreeSet<i32> = layers.iter().copied().collect();
    let primary_y = layers[0];
    let primary_left = session
        .progress
        .as_ref()
        .filter(|p| p.complete && p.y == primary_y)
        .map(|p| p.placed < p.total);
    let scope_has_blocks = layers.iter().any(|&y| {
        session.plan.layer(y).is_some_and(|row| row.totals.blocks > 0)
    });
    let revision = session.placement.revision;
    let replace_wrong = session.effective_replace_wrong(prefs);
    let last_break_tick = session.auto.last_break_tick;

    // Active dig fast path: O(1) target copy, skipping candidate ranking entirely while mining.
    let mut cancelled_mine = None;
    if let Some(mine) = session.auto.mining {
        let valid = replace_wrong && mine.revision == revision && layer_rank.contains_key(&mine.pos[1]);
        if valid && let Some(cand) = candidate_for(session, mine.pos) {
            return Ok(PlanSnapshot {
                revision,
                candidates: Vec::new(),
                layer_rank,
                primary_left,
                scope_has_blocks,
                replace_wrong,
                last_break_tick,
                mining: Some(mine),
                mine_candidate: Some(cand),
                cancelled_mine: None,
            });
        }
        cancelled_mine = session.cancel_mining();
    }

    let mut ranked: Vec<([i32; 3], CellRank)> = Vec::new();
    session.placement.for_each_block(
        |w| {
            layer_set.contains(&w[1])
                && in_reach_box(w, feet_block, reach_tenths)
                && border.is_none_or(|b| within_border(w, b))
        },
        |w, _| {
            let primary = layer_rank.get(&w[1]) == Some(&0);
            ranked.push((w, rank_cell(eye, view, w, primary)));
        },
    );
    ranked.sort_by_key(|&(_, r)| r);
    ranked.dedup_by_key(|(w, _)| *w);
    // Fair rotating window: layers larger than 128 nearby cells rotate across passes instead of
    // starving cells beyond the cap. Only rotated when nothing closer was placed last pass.
    let (start, count) = if std::mem::take(&mut session.auto.placed_last_pass) {
        session.auto.cursor = 0;
        (0, ranked.len().min(MAX_AUTO_CANDIDATES))
    } else {
        rotating_window(ranked.len(), &mut session.auto.cursor, MAX_AUTO_CANDIDATES)
    };
    let window: Vec<[i32; 3]> = if count == ranked.len() {
        ranked.into_iter().map(|(w, _)| w).collect()
    } else {
        ranked
            .iter()
            .cycle()
            .skip(start)
            .take(count)
            .map(|&(w, _)| w)
            .collect()
    };

    let candidates: Vec<Candidate> = window
        .into_iter()
        .filter_map(|pos| candidate_for(session, pos))
        .collect();
    Ok(PlanSnapshot {
        revision,
        candidates,
        layer_rank,
        primary_left,
        scope_has_blocks,
        replace_wrong,
        last_break_tick,
        mining: None,
        mine_candidate: None,
        cancelled_mine,
    })
}

fn notify(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    pause: PlacePause,
    item: Option<&str>,
) {
    let reason = auto_pause_label(pause, item);
    // Pauses are normal builder feedback, not errors: green when a layer finished, gray for
    // expected waits / manual-only cells, yellow when an item, tool or setting needs attention.
    let color = match pause {
        PlacePause::LayerDone => GREEN,
        PlacePause::OutOfReach
        | PlacePause::NoCandidate
        | PlacePause::Busy
        | PlacePause::Unloaded
        | PlacePause::NotAlive
        | PlacePause::Obstructed
        | PlacePause::CannotSurvive
        | PlacePause::NoSupportFace
        | PlacePause::UnsupportedBlock => GRAY,
        _ => YELLOW,
    };
    let mut msg = colored(tr1("msg.auto_paused", "Auto: %s", reason), color);
    for btn in pause_buttons(pause) {
        msg = msg.append(s(" ")).append(btn);
    }
    let _ = player.tell(host, msg);
}

fn pause_buttons(pause: PlacePause) -> Vec<mod_api::Text> {
    use crate::text::{run_button, tr0};
    match pause {
        PlacePause::MissingItem | PlacePause::OnlySpecialItems => vec![run_button(
            tr0("msg.auto_btn_materials", "[Materials]"),
            "/schem materials".to_string(),
            YELLOW,
        )],
        PlacePause::LayerDone => vec![
            run_button(
                tr0("msg.auto_btn_next_layer", "[Next layer]"),
                "/schem layer next".to_string(),
                GREEN,
            ),
            run_button(
                tr0("msg.auto_btn_layers", "[Layers]"),
                "/schem layer".to_string(),
                YELLOW,
            ),
        ],
        PlacePause::OutOfReach | PlacePause::NoCandidate => vec![run_button(
            tr0("msg.auto_btn_layers", "[Layers]"),
            "/schem layer".to_string(),
            YELLOW,
        )],
        PlacePause::NoSupportFace | PlacePause::CannotSurvive | PlacePause::UnsupportedBlock => {
            vec![run_button(
                tr0("msg.ctl_easy_on", "[Easy: ON]"),
                "/schem easy on".to_string(),
                AQUA,
            )]
        }
        PlacePause::WrongOff | PlacePause::WrongPresent => vec![
            run_button(
                tr0("msg.auto_btn_replace_on", "[Replace: ON]"),
                "/schem auto replace on".to_string(),
                YELLOW,
            ),
            run_button(
                tr0("msg.auto_btn_fix_auto", "[Fix with auto]"),
                "/schem auto on".to_string(),
                GREEN,
            ),
        ],
        _ => Vec::new(),
    }
}

fn plan_from_cache(
    read: &dyn Host,
    player: PlayerRef,
    key: ItemKey,
    units: u32,
    infinite: bool,
    inventory: &mut Option<Vec<(u32, ItemKey, u32, bool)>>,
    inv_dirty: &mut bool,
) -> Result<Consumption, PlacePause> {
    if *inv_dirty || inventory.is_none() {
        *inventory = Some(snapshot_stacks(read, player, key));
        *inv_dirty = false;
    } else if let Some(inv) = inventory.as_mut() {
        refresh_item_slots(read, player, inv, key);
    }
    let need = units.max(1);
    let simple: Vec<(u32, u32, bool)> = inventory
        .iter()
        .flatten()
        .filter(|(_, k, _, _)| *k == key)
        .map(|&(slot, _, count, plain)| (slot, count, plain))
        .collect();
    match plan_consumption(&simple, need, infinite) {
        Consumption::Missing { plain, special } => Err(if special > 0 && plain < need {
            PlacePause::OnlySpecialItems
        } else {
            PlacePause::MissingItem
        }),
        ok => Ok(ok),
    }
}

fn record_commit(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    cand: &Candidate,
    prep: &Prepared,
    sound_on: bool,
) -> Result<bool, (PlacePause, Option<String>)> {
    commit_one(host, player, level, prep, sound_on).map_err(|(pause, item)| {
        (pause, item.or_else(|| cand.item_name.clone()))
    })
}

fn push_placed(out: &mut TickOutcome, cand: &Candidate) {
    out.placed += 1;
    out.edited.extend(edited_cells(cand));
}

fn edited_cells(cand: &Candidate) -> Vec<[i32; 3]> {
    let mut edited = vec![cand.pos];
    if let Some(comp) = companion_pos(cand.pos, &cand.want) {
        edited.push(comp);
    }
    edited
}

/// True when `(support, face)` is adjacent to `pos` on that face, non-air and within `within_reach`.
fn support_usable(
    read: &dyn Host,
    level: LevelRef,
    pos: [i32; 3],
    support: [i32; 3],
    eye: [f64; 3],
    reach: f64,
) -> bool {
    level
        .block_state(read, support)
        .is_some_and(|got| !read.block_states().is_air(got).unwrap_or(true))
        && within_reach(eye, pos, support, reach)
}

/// Shared Missing-cell pipeline for auto-place and Easy Place. Caller holds **no** `Store` guard and
/// has already classified `cand.pos` as `CellStatus::Missing` (or is about to re-check inside
/// `commit_one`). `preferred_support` honours Easy Place's clicked support face when usable, falling
/// back to `pick_support` (floor, sides, ceiling) otherwise; `None` preserves auto-place order.
#[allow(clippy::too_many_arguments)]
pub(crate) fn place_missing_candidate(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    cand: &Candidate,
    cx: &MissingCtx,
    preferred_support: Option<([i32; 3], BlockFace)>,
    inventory: &mut Option<Vec<(u32, ItemKey, u32, bool)>>,
    inv_dirty: &mut bool,
) -> Result<MissingPlaced, (PlacePause, Option<String>)> {
    let pos = cand.pos;
    let (Some(want_game), Some(key)) = (cand.target.exact, cand.cost.key()) else {
        return Err((PlacePause::UnsupportedBlock, cand.item_name.clone()));
    };
    if cx.border.is_some_and(|b| !within_border(pos, b)) {
        return Err((PlacePause::WorldBorder, None));
    }
    if !cand.cost.placeable() {
        return Err((cand.cost.pause_reason(), cand.item_name.clone()));
    }
    {
        let read: &dyn Host = &*host;
        if cand.companion_conflict {
            return Err((PlacePause::Obstructed, None));
        }
        check_companions(
            read,
            level,
            pos,
            &cand.want,
            want_game,
            cx.eye,
            cx.reach,
            cx.border,
        )
        .map_err(|p| (p, None))?;
    }

    let fitted = level
        .update_from_neighbour_shapes(host, pos, want_game)
        .map_err(|_| (PlacePause::Unloaded, None))?;

    let (support, face, consumption) = {
        let read: &dyn Host = &*host;
        if read.block_states().has_block_entity(fitted) == Some(true) {
            return Err((PlacePause::UnsupportedBlock, cand.item_name.clone()));
        }
        match level.can_survive(read, pos, fitted) {
            Ok(true) => {}
            Ok(false) => return Err((PlacePause::CannotSurvive, None)),
            Err(_) => return Err((PlacePause::Unloaded, None)),
        }
        match level.is_unobstructed(read, pos, fitted) {
            Ok(true) => {}
            Ok(false) => return Err((PlacePause::Obstructed, None)),
            Err(_) => return Err((PlacePause::Unloaded, None)),
        }
        let picked = preferred_support
            .filter(|&(sup, _)| support_usable(read, level, pos, sup, cx.eye, cx.reach))
            .or_else(|| pick_support(read, level, pos, cx.eye, cx.reach))
            .ok_or((PlacePause::NoSupportFace, None))?;
        let (support, face) = picked;
        if !within_reach(cx.eye, pos, support, cx.reach) {
            return Err((PlacePause::OutOfReach, None));
        }

        let consumption = plan_from_cache(
            read,
            player,
            key,
            cand.cost.units,
            cx.infinite,
            inventory,
            inv_dirty,
        )
        .map_err(|pause| (pause, cand.item_name.clone()))?;

        let click_stack = ItemStack::of(key);
        if player.may_use_item_at(read, pos, face, &click_stack) == Some(false)
            || player.may_use_item_at(read, support, opposite(face), &click_stack) == Some(false)
        {
            return Err((PlacePause::Protected, None));
        }
        (support, face, consumption)
    };

    if player.place_canceled(host, pos, face, fitted) == Some(true) {
        return Err((PlacePause::Vetoed, None));
    }

    let prep = Prepared {
        pos,
        want_schem: cand.want.clone(),
        fitted,
        target: cand.target,
        support,
        face,
        cost: cand.cost.clone(),
        key,
        plan: consumption,
        infinite: cx.infinite,
    };
    match record_commit(host, player, level, cand, &prep, cx.sound_on) {
        Ok(true) => {
            *inv_dirty = true;
            Ok(MissingPlaced {
                placed: true,
                edited: edited_cells(cand),
            })
        }
        Ok(false) => Ok(MissingPlaced::default()),
        Err(err) => {
            *inv_dirty = true;
            Err(err)
        }
    }
}

/// World probes + fair digs + atomic commits with **no** `Store` guard alive.
#[allow(clippy::too_many_lines)]
fn execute(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    snap: &PlanSnapshot,
    burst: u32,
    reach: f64,
    sound_on: bool,
    now: u64,
) -> TickOutcome {
    let cx = {
        let read: &dyn Host = &*host;
        let (Some(eye), Some(level)) = (player.entity().eye_position(read), player.level(read))
        else {
            return TickOutcome {
                pause: Some((PlacePause::Unloaded, None)),
                ..TickOutcome::default()
            };
        };
        let border = level.world_border(read);
        let infinite = player.has_infinite_materials(read).unwrap_or(false);
        let attr = read
            .living(player.entity())
            .and_then(|lv| lv.attribute_value(read, "minecraft:block_interaction_range"));
        HostCtx {
            level,
            eye,
            reach,
            break_reach: effective_break_reach(reach, attr),
            border,
            infinite,
            sound_on,
            breaker: breaker_id(player.uuid()),
        }
    };
    let level = cx.level;

    // Continuing an active dig costs one block read + one vanilla `destroy_progress` per tick.
    if let Some(mine) = snap.mining {
        return continue_mine(host, player, level, snap, &cx, mine);
    }

    let eye = cx.eye;
    let border = cx.border;
    let infinite = cx.infinite;
    let mut out = TickOutcome::default();
    let mut probes = 0usize;
    let mut last_pause: Option<(PlacePause, Option<String>)> = None;
    let mut saw_missing = false;
    let mut saw_wrong = false;
    let mut saw_in_scope = snap.candidates.is_empty();
    let mut saw_out_of_reach = false;
    let mut inventory: Option<Vec<(u32, ItemKey, u32, bool)>> = None;
    let mut inv_dirty = true;

    for cand in &snap.candidates {
        if out.placed >= burst || probes >= MAX_AUTO_PROBES {
            break;
        }
        let pos = cand.pos;
        if border.is_some_and(|b| !within_border(pos, b)) {
            last_pause = Some((PlacePause::WorldBorder, None));
            continue;
        }
        if !cand.cost.placeable() {
            last_pause = Some((cand.cost.pause_reason(), cand.item_name.clone()));
            continue;
        }
        let (Some(want_game), Some(key)) = (cand.target.exact, cand.cost.key()) else {
            last_pause = Some((PlacePause::UnsupportedBlock, cand.item_name.clone()));
            continue;
        };
        probes += 1;

        // Immutable read scope A: live target classification. Wrong cells branch to the fair-dig
        // pipeline before `update_from_neighbour_shapes` / placement checks run for air cells.
        let wrong_state = {
            let read: &dyn Host = &*host;
            let got = level.block_state(read, pos);
            match classify_with(&read.block_states(), cand.target, false, got) {
                CellStatus::Placed => {
                    saw_in_scope = true;
                    continue;
                }
                CellStatus::Unknown => {
                    last_pause = Some((PlacePause::Unloaded, None));
                    continue;
                }
                CellStatus::Wrong => {
                    saw_wrong = true;
                    saw_in_scope = true;
                    if !snap.replace_wrong {
                        continue;
                    }
                    got
                }
                CellStatus::Missing => None,
            }
        };

        if let Some(got) = wrong_state {
            if !creative_break_ready(infinite, now, snap.last_break_tick) {
                last_pause = Some((PlacePause::Busy, None));
                continue;
            }
            match start_replacement(
                host,
                player,
                level,
                cand,
                got,
                want_game,
                key,
                &cx,
                snap.revision,
                &mut inventory,
                &mut inv_dirty,
            ) {
                Ok(step) => {
                    inv_dirty = true;
                    let step_placed = step.placed;
                    out.placed += step.placed;
                    out.replaced += step.replaced;
                    out.broke += step.broke;
                    out.edited.extend(step.edited);
                    out.mine_next = step.mine_next;
                    out.mine_cleared |= step.mine_cleared;
                    if out.mine_next.is_some() {
                        // One dig at a time per player, exactly like holding LMB on one block.
                        return out;
                    }
                    if let Some(p) = step.pause {
                        let need_item = matches!(
                            p.0,
                            PlacePause::MissingItem | PlacePause::OnlySpecialItems
                        );
                        last_pause = Some(p);
                        if step_placed == 0 && need_item {
                            out.pause = last_pause;
                            return out;
                        }
                    }
                    if step_placed > 0 {
                        saw_in_scope = true;
                    }
                }
                Err(pause) => {
                    inv_dirty = true;
                    if pause == PlacePause::OutOfReach {
                        saw_out_of_reach = true;
                    }
                    let item = if matches!(
                        pause,
                        PlacePause::MissingItem | PlacePause::OnlySpecialItems
                    ) {
                        cand.item_name.clone()
                    } else {
                        None
                    };
                    last_pause = Some((pause, item));
                    if matches!(
                        pause,
                        PlacePause::MissingItem
                            | PlacePause::OnlySpecialItems
                            | PlacePause::Vetoed
                            | PlacePause::Protected
                    ) {
                        break;
                    }
                }
            }
            continue;
        }

        // Missing cell: air / replaceable (grass, snow layer, water) places directly via the same
        // single-candidate pipeline Easy Place uses (no `Store` guard alive here).
        saw_missing = true;
        let mctx = MissingCtx {
            eye,
            reach,
            border,
            infinite,
            sound_on,
        };
        match place_missing_candidate(
            host,
            player,
            level,
            cand,
            &mctx,
            None,
            &mut inventory,
            &mut inv_dirty,
        ) {
            Ok(done) => {
                if done.placed {
                    out.placed += 1;
                    out.edited.extend(done.edited);
                    saw_in_scope = true;
                } else {
                    last_pause = Some((PlacePause::Busy, None));
                }
            }
            Err((pause, item)) => {
                if pause == PlacePause::OutOfReach {
                    saw_out_of_reach = true;
                }
                if matches!(pause, PlacePause::MissingItem | PlacePause::OnlySpecialItems) {
                    out.pause = Some((pause, item));
                    return out;
                }
                let stop = matches!(pause, PlacePause::Vetoed | PlacePause::Protected);
                last_pause = Some((pause, item));
                if stop {
                    break;
                }
            }
        }
    }

    // Distinguish "everything in these layers is placed" from "wrong blocks remain with Replace off"
    // and from "cells remain outside reach".
    let primary_done = snap.layer_rank.len() == 1
        && snap.primary_left == Some(false)
        && !saw_missing
        && !saw_wrong
        && out.placed == 0;
    let scope_incomplete = snap.scope_has_blocks && snap.primary_left != Some(false);
    out.pause = if out.placed > 0 && out.placed >= burst {
        None
    } else if primary_done || (!scope_incomplete && !saw_missing && !saw_wrong && out.placed == 0) {
        Some((PlacePause::LayerDone, None))
    } else if let Some(p) = last_pause {
        if saw_out_of_reach
            && !matches!(
                p.0,
                PlacePause::MissingItem
                    | PlacePause::OnlySpecialItems
                    | PlacePause::NeedsTool
                    | PlacePause::Vetoed
                    | PlacePause::Protected
            )
        {
            Some((PlacePause::OutOfReach, None))
        } else {
            Some(p)
        }
    } else if saw_wrong && !snap.replace_wrong {
        Some((PlacePause::WrongOff, None))
    } else if saw_in_scope || !saw_missing {
        Some((PlacePause::OutOfReach, None))
    } else {
        Some((PlacePause::NoCandidate, None))
    };
    out
}

/// Undo a temporary hotbar tool switch when pre-break veto checks refuse the swap.
fn undo_tool_switch(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    tool_slot: Option<u32>,
    restore_slot: Option<u32>,
) {
    let restore = match (tool_slot, restore_slot) {
        (Some(tool), Some(prev)) if tool < 9 && prev < 9 => {
            let read: &dyn Host = &*host;
            (player.selected_slot(read) == Some(tool as usize)).then_some(prev as usize)
        }
        _ => None,
    };
    if let Some(prev) = restore {
        let _ = player.set_selected_slot(host, prev);
    }
}

/// Validate wrong-block safety + target placeability + real item cost + harvest tool + both mod
/// vetoes BEFORE starting any dig, then advance the first mining tick immediately (instant-break
/// blocks such as torches / buttons / flowers break and place in this same pass).
#[allow(clippy::too_many_arguments)]
fn start_replacement(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    cand: &Candidate,
    got: GameState,
    want_game: GameState,
    key: ItemKey,
    cx: &HostCtx,
    revision: u64,
    inventory: &mut Option<Vec<(u32, ItemKey, u32, bool)>>,
    inv_dirty: &mut bool,
) -> Result<TickOutcome, PlacePause> {
    let pos = cand.pos;
    {
        let read: &dyn Host = &*host;
        let states = read.block_states();
        // Never auto-break containers / signs / spawners, nor unbreakable states (bedrock, barriers).
        if states.has_block_entity(got) == Some(true) {
            return Err(PlacePause::UnsafeBreak);
        }
        match states.destroy_speed(got) {
            Some(h) if h >= 0.0 => {}
            Some(_) => return Err(PlacePause::UnsafeBreak),
            None => return Err(PlacePause::Unloaded),
        }
        if !within_break_reach(cx.eye, pos, cx.break_reach) {
            return Err(PlacePause::OutOfReach);
        }
        if cand.companion_conflict {
            return Err(PlacePause::Obstructed);
        }
        check_companions(read, level, pos, &cand.want, want_game, cx.eye, cx.reach, cx.border)?;
    }

    let fitted = level
        .update_from_neighbour_shapes(host, pos, want_game)
        .map_err(|_| PlacePause::Unloaded)?;

    let (face, requires_tool, selected, hotbar_correct, held_debug_stick) = {
        let read: &dyn Host = &*host;
        let states = read.block_states();
        if states.has_block_entity(fitted) == Some(true) {
            return Err(PlacePause::UnsupportedBlock);
        }
        match level.can_survive(read, pos, fitted) {
            Ok(true) => {}
            Ok(false) => return Err(PlacePause::CannotSurvive),
            Err(_) => return Err(PlacePause::Unloaded),
        }
        match level.is_unobstructed(read, pos, fitted) {
            Ok(true) => {}
            Ok(false) => return Err(PlacePause::Obstructed),
            Err(_) => return Err(PlacePause::Unloaded),
        }
        let Some((support, face)) = pick_support(read, level, pos, cx.eye, cx.reach) else {
            return Err(PlacePause::NoSupportFace);
        };
        if !within_reach(cx.eye, pos, support, cx.reach) {
            return Err(PlacePause::OutOfReach);
        }
        // Affordability is required *before* mining so we never break what we cannot replace.
        plan_from_cache(
            read,
            player,
            key,
            cand.cost.units,
            cx.infinite,
            inventory,
            inv_dirty,
        )?;
        let click = ItemStack::of(key);
        if player.may_use_item_at(read, pos, face, &click) == Some(false)
            || player.may_use_item_at(read, support, opposite(face), &click) == Some(false)
        {
            return Err(PlacePause::Protected);
        }
        let requires_tool = !cx.infinite && states.requires_correct_tool(got).unwrap_or(false);
        let selected = player.selected_slot(read);
        let mut hotbar_correct = Vec::new();
        let mut held_debug_stick = false;
        let held_slot = selected
            .filter(|&s| s < 9)
            .and_then(|s| u32::try_from(s).ok());
        let _ = player.with_inventory(read, |inv| {
            if let Some(slot) = held_slot
                && let Some(held) = inv.get(slot)
            {
                held_debug_stick = held.item().id(read) == Some("minecraft:debug_stick");
            }
            if requires_tool {
                for slot in 0..9u32 {
                    if let Some(view) = inv.get(slot)
                        && let Some(st) = view.project()
                    {
                        let ok = states.is_correct_tool_for_drops(&st, got) == Some(true);
                        hotbar_correct.push((slot, ok));
                    }
                }
            }
        });
        (face, requires_tool, selected, hotbar_correct, held_debug_stick)
    };

    // `break_canceled` treats a held debug stick as a property-cycle click (vanilla behaviour);
    // never mutate a builder's debug stick via a dry-run break check.
    if held_debug_stick {
        return Err(PlacePause::UnsafeBreak);
    }
    // Hook-running harvest queries take `host` with no `read` borrow alive.
    let held_harvests = !requires_tool
        || player.has_correct_tool_for_drops(host, level, pos, got) == Some(true);
    let tool_slot = choose_tool_slot(held_harvests, requires_tool, &hotbar_correct)?;
    let mut restore_slot = None;
    if let Some(slot) = tool_slot {
        let Some(prev) = selected.filter(|&s| s < 9) else {
            return Err(PlacePause::NeedsTool);
        };
        if !player.set_selected_slot(host, slot as usize) {
            return Err(PlacePause::Busy);
        }
        restore_slot = Some(prev as u32);
        if player.has_correct_tool_for_drops(host, level, pos, got) != Some(true) {
            undo_tool_switch(host, player, tool_slot, restore_slot);
            return Err(PlacePause::NeedsTool);
        }
    }

    let veto = if player.place_canceled(host, pos, face, fitted) == Some(true) {
        Some(PlacePause::Vetoed)
    } else {
        match player.break_canceled(host, pos) {
            Some(false) => None,
            Some(true) => Some(PlacePause::Protected),
            None => Some(PlacePause::Unloaded),
        }
    };
    if let Some(pause) = veto {
        undo_tool_switch(host, player, tool_slot, restore_slot);
        return Err(pause);
    }

    let mine = MineTarget::start(pos, revision, got, tool_slot, restore_slot);
    Ok(advance_mine(host, player, level, cand, cx, mine))
}

fn continue_mine(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    snap: &PlanSnapshot,
    cx: &HostCtx,
    mine: MineTarget,
) -> TickOutcome {
    let cand = snap
        .mine_candidate
        .as_ref()
        .filter(|c| c.pos == mine.pos && c.cost.placeable());
    let check: Result<(), Option<PlacePause>> = if cand.is_none() {
        Err(Some(PlacePause::UnsupportedBlock))
    } else if mine.revision != snap.revision {
        Err(Some(PlacePause::Busy))
    } else if cx.border.is_some_and(|b| !within_border(mine.pos, b)) {
        Err(Some(PlacePause::WorldBorder))
    } else if !within_break_reach(cx.eye, mine.pos, cx.break_reach) {
        Err(Some(PlacePause::OutOfReach))
    } else {
        let read: &dyn Host = &*host;
        match level.block_state(read, mine.pos) {
            None => Err(Some(PlacePause::Unloaded)),
            Some(now) if now == mine.wrong => match mine.tool_slot {
                None => Ok(()),
                Some(ts) => {
                    let held = player.selected_slot(read) == Some(ts as usize);
                    let present = held
                        && player
                            .with_inventory(read, |inv| inv.get(ts).is_some())
                            .unwrap_or(false);
                    if present {
                        Ok(())
                    } else {
                        // Player changed hotbar slot or tool ran out: stop quietly, never override.
                        Err(None)
                    }
                }
            },
            // Changed underneath us (another player, physics, listener): stop and re-plan quietly.
            Some(_) => Err(None),
        }
    };
    if let Err(pause) = check {
        clear_mining_host(host, player, mine);
        return TickOutcome {
            mine_cleared: true,
            pause: pause.map(|p| (p, None)),
            ..TickOutcome::default()
        };
    }
    let Some(cand) = cand else {
        return TickOutcome {
            mine_cleared: true,
            ..TickOutcome::default()
        };
    };
    advance_mine(host, player, level, cand, cx, mine)
}

fn advance_mine(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    cand: &Candidate,
    cx: &HostCtx,
    mut mine: MineTarget,
) -> TickOutcome {
    let step = if cx.infinite {
        1.0
    } else {
        player
            .destroy_progress(host, level, mine.pos, mine.wrong)
            .unwrap_or(0.0)
    };
    match mine.advance(step) {
        MineStep::Continue { stage, swing } => {
            let _ = level.set_break_progress(host, cx.breaker, mine.pos, stage);
            if swing && let Some(living) = host.living(player.entity()) {
                living.swing(host, Hand::Main, true);
            }
            TickOutcome {
                mine_next: Some(mine),
                ..TickOutcome::default()
            }
        }
        MineStep::NoProgress => {
            clear_mining_host(host, player, mine);
            TickOutcome {
                mine_cleared: true,
                pause: Some((PlacePause::NeedsTool, None)),
                ..TickOutcome::default()
            }
        }
        MineStep::TimedOut => {
            clear_mining_host(host, player, mine);
            TickOutcome {
                mine_cleared: true,
                pause: Some((PlacePause::UnsafeBreak, None)),
                ..TickOutcome::default()
            }
        }
        MineStep::Ready => break_and_place(host, player, level, cand, cx, mine),
    }
}

fn break_and_place(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    cand: &Candidate,
    cx: &HostCtx,
    mine: MineTarget,
) -> TickOutcome {
    let mut out = TickOutcome {
        mine_cleared: true,
        ..TickOutcome::default()
    };
    // Re-verify harvestability at the moment of removal: if the player switched away from their
    // own tool mid-dig (`tool_slot == None`), never break a `requires_correct_tool` block empty-handed.
    let needs_no_recheck = {
        let read: &dyn Host = &*host;
        cx.infinite || read.block_states().requires_correct_tool(mine.wrong) != Some(true)
    };
    if !needs_no_recheck
        && player.has_correct_tool_for_drops(host, level, mine.pos, mine.wrong) != Some(true)
    {
        clear_mining_host(host, player, mine);
        out.pause = Some((PlacePause::NeedsTool, None));
        return out;
    }
    // Vanilla player break: fires `break_block`, rolls loot for the main-hand tool, applies wear /
    // exhaustion / mined stat, and puts remaining drops into the player's inventory (overflow drops
    // at their feet). Runs outside `host.transaction` because it writes the live level directly.
    let broke = player.destroy_block(host, mine.pos, true);
    clear_mining_host(host, player, mine);
    if broke {
        out.broke = 1;
        out.edited.push(mine.pos);
        if let Some(living) = host.living(player.entity()) {
            living.swing(host, Hand::Main, true);
        }
    }
    let (Some(want_game), Some(key)) = (cand.target.exact, cand.cost.key()) else {
        out.pause = Some((PlacePause::UnsupportedBlock, cand.item_name.clone()));
        return out;
    };
    {
        let read: &dyn Host = &*host;
        match classify_with(&read.block_states(), cand.target, false, level.block_state(read, mine.pos)) {
            CellStatus::Missing => {}
            CellStatus::Placed => return out,
            CellStatus::Wrong if !broke => {
                out.pause = Some((PlacePause::Protected, None));
                return out;
            }
            CellStatus::Wrong | CellStatus::Unknown => {
                out.pause = Some((PlacePause::Busy, None));
                return out;
            }
        }
    }
    // If a break listener vetoed (`broke == false` but state became replaceable), still safe to place.
    match place_cleared(host, player, level, cand, want_game, key, cx) {
        Ok(true) => {
            push_placed(&mut out, cand);
            if broke {
                out.replaced = 1;
            }
        }
        Ok(false) => out.pause = Some((PlacePause::Busy, None)),
        Err(err) => out.pause = Some(err),
    }
    out
}

/// Place into a just-cleared wrong cell: neighbour shapes are re-fitted *after* the break (walls /
/// fences / stairs / redstone change when a neighbour is removed) and inventory is re-read fresh so
/// pristine drops from the broken block are available too, then committed in one atomic transaction.
fn place_cleared(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    cand: &Candidate,
    want_game: GameState,
    key: ItemKey,
    cx: &HostCtx,
) -> Result<bool, (PlacePause, Option<String>)> {
    let pos = cand.pos;
    let fitted = level
        .update_from_neighbour_shapes(host, pos, want_game)
        .map_err(|_| (PlacePause::Unloaded, None))?;
    let (support, face, plan) = {
        let read: &dyn Host = &*host;
        let states = read.block_states();
        if states.has_block_entity(fitted) == Some(true) {
            return Err((PlacePause::UnsupportedBlock, cand.item_name.clone()));
        }
        match level.can_survive(read, pos, fitted) {
            Ok(true) => {}
            Ok(false) => return Err((PlacePause::CannotSurvive, None)),
            Err(_) => return Err((PlacePause::Unloaded, None)),
        }
        match level.is_unobstructed(read, pos, fitted) {
            Ok(true) => {}
            Ok(false) => return Err((PlacePause::Obstructed, None)),
            Err(_) => return Err((PlacePause::Unloaded, None)),
        }
        check_companions(read, level, pos, &cand.want, fitted, cx.eye, cx.reach, cx.border)
            .map_err(|p| (p, None))?;
        let (support, face) =
            pick_support(read, level, pos, cx.eye, cx.reach).ok_or((PlacePause::NoSupportFace, None))?;
        if !within_reach(cx.eye, pos, support, cx.reach) {
            return Err((PlacePause::OutOfReach, None));
        }
        let offers = snapshot_stacks(read, player, key);
        let simple: Vec<(u32, u32, bool)> = offers
            .into_iter()
            .filter(|(_, k, _, _)| *k == key)
            .map(|(slot, _, count, plain)| (slot, count, plain))
            .collect();
        let need = cand.cost.units.max(1);
        let plan = match plan_consumption(&simple, need, cx.infinite) {
            Consumption::Missing { plain, special } => {
                let pause = if special > 0 && plain < need {
                    PlacePause::OnlySpecialItems
                } else {
                    PlacePause::MissingItem
                };
                return Err((pause, cand.item_name.clone()));
            }
            ok => ok,
        };
        let click = ItemStack::of(key);
        if player.may_use_item_at(read, pos, face, &click) == Some(false)
            || player.may_use_item_at(read, support, opposite(face), &click) == Some(false)
        {
            return Err((PlacePause::Protected, None));
        }
        (support, face, plan)
    };
    let prep = Prepared {
        pos,
        want_schem: cand.want.clone(),
        fitted,
        target: cand.target,
        support,
        face,
        cost: cand.cost.clone(),
        key,
        plan,
        infinite: cx.infinite,
    };
    record_commit(host, player, level, cand, &prep, cx.sound_on)
}

#[allow(clippy::too_many_arguments)]
fn check_companions(
    host: &dyn Host,
    level: LevelRef,
    pos: [i32; 3],
    want: &SchemState,
    placed_state: GameState,
    eye: [f64; 3],
    reach: f64,
    border: Option<[f64; 4]>,
) -> Result<(), PlacePause> {
    let Some(comp) = companion_pos(pos, want) else {
        return Ok(());
    };
    if border.is_some_and(|b| !within_border(comp, b)) {
        return Err(PlacePause::WorldBorder);
    }
    let center = [comp[0] as f64 + 0.5, comp[1] as f64 + 0.5, comp[2] as f64 + 0.5];
    let dist2 = (0..3)
        .map(|i| (eye[i] - center[i]).powi(2))
        .sum::<f64>();
    if dist2 > (reach + 1.0) * (reach + 1.0) {
        return Err(PlacePause::OutOfReach);
    }
    let got = level.block_state(host, comp).ok_or(PlacePause::Unloaded)?;
    let states = host.block_states();
    let clear = states.is_air(got).unwrap_or(false) || states.replaceable(got).unwrap_or(false);
    if !clear {
        return Err(PlacePause::Obstructed);
    }
    // Air has an empty collision shape and is trivially unobstructed; test the placed block's
    // shape (doors / beds collide) so entities standing in the companion cell block placement.
    match level.is_unobstructed(host, comp, placed_state) {
        Ok(true) => Ok(()),
        Ok(false) => Err(PlacePause::Obstructed),
        Err(_) => Err(PlacePause::Unloaded),
    }
}

fn pick_support(
    host: &dyn Host,
    level: LevelRef,
    pos: [i32; 3],
    eye: [f64; 3],
    reach: f64,
) -> Option<([i32; 3], BlockFace)> {
    let states = host.block_states();
    for d in SUPPORT_OFFSETS {
        let Some(face) = face_from_offset(d) else {
            continue;
        };
        let (Some(nx), Some(ny), Some(nz)) = (
            pos[0].checked_add(d[0]),
            pos[1].checked_add(d[1]),
            pos[2].checked_add(d[2]),
        ) else {
            continue;
        };
        let n = [nx, ny, nz];
        let Some(got) = level.block_state(host, n) else {
            continue;
        };
        if states.is_air(got).unwrap_or(true) {
            continue;
        }
        // `within_reach` checks both the target AABB + centre cap and this support AABB.
        if within_reach(eye, pos, n, reach) {
            return Some((n, face));
        }
    }
    None
}

fn opposite(face: BlockFace) -> BlockFace {
    match face {
        BlockFace::Down => BlockFace::Up,
        BlockFace::Up => BlockFace::Down,
        BlockFace::North => BlockFace::South,
        BlockFace::South => BlockFace::North,
        BlockFace::West => BlockFace::East,
        BlockFace::East => BlockFace::West,
        // `BlockFace` is `#[non_exhaustive]`; `face_from_offset` only ever produces the six above.
        _ => BlockFace::Up,
    }
}

fn snapshot_stacks(host: &dyn Host, player: PlayerRef, key: ItemKey) -> Vec<(u32, ItemKey, u32, bool)> {
    let mut out = Vec::new();
    let _ = player.with_inventory(host, |inv| {
        for slot in (0..36u32).chain(std::iter::once(40u32)) {
            if let Some(view) = inv.get(slot)
                && view.item() == key
            {
                let plain = view
                    .damage_component()
                    .is_none()
                    && view.project().is_some_and(|st| pristine(&st, key));
                out.push((slot, key, view.count(), plain));
            }
        }
    });
    out
}

fn refresh_item_slots(
    host: &dyn Host,
    player: PlayerRef,
    inv: &mut Vec<(u32, ItemKey, u32, bool)>,
    key: ItemKey,
) {
    if inv.iter().any(|&(_, k, _, _)| k == key) {
        return;
    }
    let fresh = snapshot_stacks(host, player, key);
    inv.retain(|&(_, k, _, _)| k != key);
    inv.extend(fresh);
}

/// The sole world + inventory commit. Everything inside `host.transaction` either commits as one
/// unit or rolls back: staged block (`setPlacedBy` + `entity_place`), pristine slot decrements,
/// deferred placement sound and `StatType::Used`.
fn commit_one(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    level: LevelRef,
    prep: &Prepared,
    sound_on: bool,
) -> Result<bool, (PlacePause, Option<String>)> {
    let stat = prep
        .cost
        .item_id()
        .map(|id| (id.to_string(), i32::try_from(prep.cost.units.max(1)).unwrap_or(1)));
    let result: Result<(), TransactionError<PlacePause>> = host.transaction(|tx_host, _tx| {
        // Immutable read phase ends before any `&mut dyn ServerHost` write below.
        let (staged, sound) = {
            let read: &dyn Host = &*tx_host;
            match player.game_mode(read) {
                Some(GameMode::Spectator) => return Err(PlacePause::Spectator),
                Some(GameMode::Adventure) => return Err(PlacePause::MayNotBuild),
                _ => {}
            }
            if let Some(living) = read.living(player.entity())
                && living.health(read).is_some_and(|hp| hp <= 0.0)
            {
                return Err(PlacePause::NotAlive);
            }
            if player.may_build(read) == Some(false) {
                return Err(PlacePause::MayNotBuild);
            }
            let got = level.block_state(read, prep.pos);
            match classify_with(&read.block_states(), prep.target, false, got) {
                CellStatus::Missing => {}
                CellStatus::Placed | CellStatus::Wrong => return Err(PlacePause::Busy),
                CellStatus::Unknown => return Err(PlacePause::Unloaded),
            }
            if let Some(comp) = companion_pos(prep.pos, &prep.want_schem) {
                let cgot = level.block_state(read, comp).ok_or(PlacePause::Unloaded)?;
                let st = read.block_states();
                if !(st.is_air(cgot).unwrap_or(false) || st.replaceable(cgot).unwrap_or(false)) {
                    return Err(PlacePause::Obstructed);
                }
            }

            // Re-read every chosen slot inside the journal before staging the block.
            let decrements: Vec<(u32, u32)> = match &prep.plan {
                Consumption::Infinite => Vec::new(),
                Consumption::Consume(takes) => takes.clone(),
                Consumption::Missing { .. } => return Err(PlacePause::MissingItem),
            };
            if decrements.is_empty() && !prep.infinite {
                return Err(PlacePause::MissingItem);
            }
            let key = prep.key;
            let staged = player
                .with_inventory(read, |inv| {
                    let mut out = Vec::with_capacity(decrements.len());
                    for &(slot, take) in &decrements {
                        if !usable_slot(slot) {
                            return Err(PlacePause::MissingItem);
                        }
                        let view = inv.get(slot).ok_or(PlacePause::MissingItem)?;
                        if view.item() != key
                            || view.count() < take
                            || view.damage_component().is_some()
                        {
                            return Err(PlacePause::MissingItem);
                        }
                        let st = view.project().ok_or(PlacePause::MissingItem)?;
                        if !pristine(&st, key) {
                            return Err(PlacePause::MissingItem);
                        }
                        // `shrink` yields `None` when the stack empties; `set_inventory_slot`
                        // takes `Option<ItemStack>` so an emptied slot is cleared atomically.
                        out.push((slot, st.shrink(take)));
                    }
                    Ok(out)
                })
                .ok_or(PlacePause::Busy)??;

            let click = ItemStack::of(key);
            if player.may_use_item_at(read, prep.pos, prep.face, &click) == Some(false)
                || player.may_use_item_at(read, prep.support, opposite(prep.face), &click)
                    == Some(false)
            {
                return Err(PlacePause::Protected);
            }
            let sound = if sound_on {
                read.block_states().sound(prep.fitted)
            } else {
                None
            };
            (staged, sound)
        };

        player
            .place_block(tx_host, level, prep.pos, prep.fitted, prep.face, true)
            .map_err(map_refusal)?;

        for (slot, next) in staged {
            player
                .set_inventory_slot(tx_host, slot, next)
                .map_err(|_| PlacePause::Busy)?;
        }

        if let Some(snd) = sound {
            let at = prep.pos.map(|v| f64::from(v) + 0.5);
            level.play_sound(
                tx_host,
                snd.place.as_str(),
                at,
                SoundSource::Blocks,
                snd.volume,
                snd.pitch,
                None,
            );
        }
        if let Some((id, amount)) = &stat {
            player.award_stat(tx_host, StatType::Used, id, *amount);
        }
        Ok(())
    });

    match result {
        Ok(()) => {
            if let Some(living) = host.living(player.entity()) {
                living.swing(host, Hand::Main, true);
            }
            Ok(true)
        }
        Err(TransactionError::Aborted(pause)) => Err((pause, None)),
        Err(TransactionError::Unavailable | TransactionError::InvalidContext) => {
            Err((PlacePause::Busy, None))
        }
        Err(TransactionError::CommitRefused) => Err((PlacePause::Vetoed, None)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use schem_core::plan::MappedState;
    use schem_core::schematic::{Metadata, Region};
    use schem_core::{Placement, Schematic};

    fn plan_for(heights: &[i32]) -> PlacementPlan {
        let mut regions = Vec::new();
        for &y in heights {
            regions.push(Region::from_fn(
                &format!("r{y}"),
                [0, y, 0],
                [2, 1, 1],
                |[_x, _, _]| SchemState::new("minecraft:stone", &[]),
            ));
        }
        let schem = Schematic {
            version: 7,
            data_version: 4671,
            metadata: Metadata::default(),
            regions,
        };
        let p = Placement::new("layers.litematic".into(), schem, [0, 0, 0]).unwrap();
        let map = |_: &SchemState| MappedState::Item {
            id: "minecraft:stone".into(),
            per: 1,
            fluid: false,
        };
        PlacementPlan::build(&p, &map, false)
    }

    #[test]
    fn active_layer_windows_are_bottom_up_and_skip_empty_layers() {
        let plan = plan_for(&[-61, -59, -58, -55, -52]);
        assert_eq!(
            active_layers(&plan, LayerMode::All, -60, 4),
            vec![-59, -58, -55, -52]
        );
        assert_eq!(
            active_layers(&plan, LayerMode::Single(-60), -60, 4),
            Vec::<i32>::new()
        );
        assert_eq!(
            active_layers(&plan, LayerMode::Single(-59), -59, 4),
            vec![-59]
        );
        assert_eq!(
            active_layers(&plan, LayerMode::Below(-55), -55, 3),
            vec![-59, -58, -55]
        );
        assert_eq!(
            active_layers(&plan, LayerMode::Above(-59), -59, 2),
            vec![-59, -58]
        );
        assert_eq!(
            active_layers(&plan, LayerMode::Range(-58, -61), -58, 4),
            vec![-61, -59, -58]
        );
        assert!(active_layers(&plan, LayerMode::All, -61, 0).is_empty());
        // Non-empty layers need not be adjacent Y values: `Below` still takes the lowest `max`.
        assert_eq!(
            active_layers(&plan, LayerMode::Below(-52), -52, 3),
            vec![-58, -55, -52]
        );
        assert_eq!(
            active_layers(&plan, LayerMode::All, 40, 4),
            vec![-61, -59, -58, -55],
            "above the whole build, `All` falls back to the lowest non-empty layers"
        );
    }

    #[test]
    fn companion_cells_cover_doors_tall_plants_and_beds_only() {
        let door = SchemState::new("minecraft:oak_door", &[("half", "lower"), ("facing", "north")]);
        assert_eq!(companion_pos([4, 64, -2], &door), Some([4, 65, -2]));
        let slab = SchemState::new("minecraft:oak_slab", &[("type", "bottom")]);
        assert_eq!(companion_pos([0, 0, 0], &slab), None);
        let stone = SchemState::new("minecraft:stone", &[]);
        assert_eq!(companion_pos([0, 0, 0], &stone), None);
        let bed = SchemState::new("minecraft:red_bed", &[("part", "foot"), ("facing", "east")]);
        assert_eq!(companion_pos([4, 64, -2], &bed), Some([5, 64, -2]));
        let door_top = SchemState::new("minecraft:oak_door", &[("half", "upper")]);
        assert_eq!(companion_pos([4, 65, -2], &door_top), None);
        assert_eq!(
            companion_pos([0, i32::MAX, 0], &door),
            None,
            "overflowing companion must be refused, not wrapped"
        );
        let door_upper = SchemState::new("minecraft:oak_door", &[("half", "upper"), ("facing", "north")]);
        let bed_head = SchemState::new("minecraft:red_bed", &[("part", "head"), ("facing", "east")]);
        let air = SchemState::air();
        let void_cell = SchemState::new("minecraft:structure_void", &[]);
        assert!(companion_matches(&door, &door_upper));
        assert!(companion_matches(&bed, &bed_head));
        assert!(!companion_matches(&door, &stone), "stone over a door base conflicts");
        assert!(!companion_matches(&door, &air), "explicit air over a door base conflicts");
        assert!(!companion_matches(&door, &void_cell));
        assert!(!companion_matches(&door, &bed_head));
        assert!(!companion_matches(&stone, &stone));
    }

    #[test]
    fn tick_outcome_tracks_companions_and_replacement_subset() {
        let mut out = TickOutcome::default();
        assert_eq!((out.placed, out.replaced, out.broke), (0, 0, 0));
        assert!(out.mine_next.is_none() && !out.mine_cleared && out.pause.is_none());
        let door = SchemState::new("minecraft:oak_door", &[("half", "lower"), ("facing", "north")]);
        let cand = Candidate {
            pos: [4, 64, -2],
            want: door,
            target: TargetState::default(),
            cost: PlaceCost::default(),
            item_name: None,
            companion_conflict: false,
        };
        push_placed(&mut out, &cand);
        out.broke = 1;
        out.replaced = 1;
        assert_eq!(out.placed, 1);
        assert_eq!(out.replaced, 1, "replaced counts the wrong-block subset of placed");
        assert_eq!(out.edited, vec![[4, 64, -2], [4, 65, -2]], "base + upper door half marked");
    }

    #[test]
    fn refusal_mapping_and_tx_errors_keep_items_safe() {
        assert_eq!(
            map_refusal(PlayerWorldRefusal::Canceled),
            PlacePause::Vetoed
        );
        assert_eq!(
            map_refusal(PlayerWorldRefusal::Dead),
            PlacePause::NotAlive
        );
        assert_eq!(
            map_refusal(PlayerWorldRefusal::NotLoaded { pos: [0, 0, 0] }),
            PlacePause::Unloaded
        );
        assert_eq!(
            map_refusal(PlayerWorldRefusal::OutOfWorld { pos: [0, 300, 0] }),
            PlacePause::WorldBorder
        );
        // `PlayerWorldRefusal` is `#[non_exhaustive]`: `map_refusal` keeps a safe `_ => Busy`
        // fallback so future SDK variants still abort and roll back the transaction.
    }
}

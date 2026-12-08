//! Opt-in, Survival-fair transactional auto-placer (v0.3.1).
//!
//! This module is the **only** world / inventory writer in `schem_planner`:
//! - Default OFF per player, never persisted, stopped on transform / unload / disable.
//! - Places only `Missing` cells (never breaks or overwrites wrong blocks), base halves only,
//!   skips fluids, block entities, companion-bearing states and unresolved items.
//! - Enforces dimension, alive / non-Spectator, `may_build`, world border, reach to target and
//!   clicked support, `can_survive`, `is_unobstructed`, `may_use_item_at` (both target and clicked
//!   neighbour) and mod `entity_place` vetoes.
//! - Consumes only pristine real inventory stacks (`0..36` main/hotbar and `40` offhand): no
//!   renamed / NBT / damaged / container stacks are touched. Creative (`has_infinite_materials`)
//!   still requires a real matching stack and never fabricates one.
//! - One `host.transaction` per block stages `player.place_block` + pristine stack decrements
//!   (+ deferred place sound / Used stat) so any refusal rolls back block and items together.
//! - Bounded per tick: at most `MAX_AUTO_CANDIDATES` ranked cells, `MAX_AUTO_PROBES` world probes
//!   and `prefs.auto_burst` (`1..=4`) single-block transactions per `auto_interval` ticks.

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
        CellRank, Consumption, MAX_AUTO_CANDIDATES, MAX_AUTO_LAYERS, MAX_AUTO_PROBES, PlaceCost,
        PlacePause, face_from_offset, in_reach_box, plan_consumption, rank_cell, reach_blocks,
        rotating_window, usable_slot, within_border, within_reach,
    },
    session::{CellStatus, Store, TargetState, classify_with},
    text::{GRAY, RED, YELLOW, auto_pause_label, colored, s, tr1},
};
use schem_core::BlockState as SchemState;
use schem_core::LayerMode;
use schem_core::plan::{MappedState, PlacementPlan};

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
        LayerMode::Range(a, b) => collect_up(plan, a.min(b), b.max(b), max),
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
struct Candidate {
    pos: [i32; 3],
    want: SchemState,
    target: TargetState,
    cost: PlaceCost,
    item_name: Option<String>,
    /// `setPlacedBy`'s second cell (door top / bed head / tall plant) is itself a wanted non-air cell.
    companion_conflict: bool,
}

struct PlanSnapshot {
    revision: u64,
    candidates: Vec<Candidate>,
    layer_rank: BTreeMap<i32, u8>,
    primary_left: Option<bool>,
    scope_has_blocks: bool,
}

struct TickOutcome {
    placed: u32,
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
            if session.auto.enabled {
                session.stop_auto();
            }
            drop(store);
            return;
        }
        if once {
            session.auto.mark_run(now);
        } else if !session.auto.enabled || !session.auto.due(now, prefs.auto_interval) {
            return;
        } else {
            // Claim this window now so re-entrant notices cannot double-fire in one tick.
            session.auto.mark_run(now);
        }
        let read: &dyn Host = host;
        let reach_tenths = prefs.auto_reach_tenths;
        let reach = reach_blocks(reach_tenths);
        let burst = if once {
            1
        } else {
            session.auto.burst(prefs.auto_burst) as u32
        };
        let sound_on = prefs.auto_sound;
        match build_snapshot(read, player, session, reach_tenths) {
            Ok(snap) => (reach_tenths, sound_on, burst, Ok(snap)),
            Err((pause, item)) => {
                let announce = session.auto.record_pause(pause, item.clone(), now);
                session.invalidate_hud();
                (
                    reach_tenths,
                    sound_on,
                    burst,
                    Err((pause, item, announce && !once)),
                )
            }
        }
    };
    // `Store` is released before every level read, inventory read, chat send and transaction.

    match snap {
        Ok(snap) => {
            let revision = snap.revision;
            let out = execute(host, player, &snap, burst, reach_blocks(reach_tenths), sound_on);
            let mut store = Store::lock(&shared.store);
            let Some(session) = store.sessions.get_mut(&player.uuid()) else {
                return;
            };
            if session.placement.revision != revision {
                // Transform changed mid-step: never attribute writes to a moved placement.
                return;
            }
            if out.placed > 0 {
                session.auto.record_placed(out.placed as usize, now);
                session.inv_dirty = true;
                session.request_holo_full();
            }
            let mut chat = None;
            if let Some((pause, item)) = &out.pause {
                let announce = session.auto.record_pause(*pause, item.clone(), now);
                chat = Some((*pause, item.clone(), announce && !once));
            } else if out.placed > 0 {
                session.auto.pause = None;
                session.auto.pause_item = None;
            }
            session.invalidate_hud();
            drop(store);
            shared.mark_hud_dirty();
            if let Some((pause, item, true)) = chat {
                notify(shared, host, player, pause, item.as_deref());
            }
        }
        Err((pause, item, announce)) => {
            shared.mark_hud_dirty();
            if announce {
                notify(shared, host, player, pause, item.as_deref());
            }
        }
    }
}

fn build_snapshot(
    read: &dyn Host,
    player: PlayerRef,
    session: &mut crate::session::Session,
    reach_tenths: u32,
) -> Result<PlanSnapshot, (PlacePause, Option<String>)> {
    if player.dimension(read).map(|d| d.as_str().to_string()).as_deref()
        != Some(session.dimension.as_str())
    {
        return Err((PlacePause::OtherDimension, None));
    }
    match player.game_mode(read) {
        Some(GameMode::Spectator) => return Err((PlacePause::Spectator, None)),
        Some(GameMode::Adventure) => return Err((PlacePause::MayNotBuild, None)),
        Some(GameMode::Survival | GameMode::Creative) | None => {}
    }
    if player.is_spectator(read) == Some(true) {
        return Err((PlacePause::Spectator, None));
    }
    if let Some(living) = read.living(player.entity())
        && living.health(read).is_some_and(|hp| hp <= 0.0)
    {
        return Err((PlacePause::NotAlive, None));
    }
    if player.may_build(read) == Some(false) {
        return Err((PlacePause::MayNotBuild, None));
    }
    let (Some(level), Some(eye), Some(feet)) = (
        player.level(read),
        player.entity().eye_position(read),
        player.entity().position(read),
    ) else {
        return Err((PlacePause::Unloaded, None));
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
        return Err((PlacePause::LayerDone, None));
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

    let mut candidates = Vec::new();
    for pos in window {
        let Some(r) = session.placement.wanted_ref(pos) else {
            continue;
        };
        let want = session.placement.palette_state(r);
        if want.is_air() || want.is_void() {
            continue;
        }
        let (Some(&target), Some(cost)) = (
            session.targets.get(r.0).and_then(|p| p.get(r.1 as usize)),
            session.place_costs.get(r.0).and_then(|p| p.get(r.1 as usize)),
        ) else {
            continue;
        };
        let item_name = cost.item_id().map(|id| session.items.name_of(id));
        let companion_conflict = companion_pos(pos, want).is_some_and(|comp| {
            session
                .placement
                .wanted(comp)
                .is_some_and(|cw| !cw.is_void() && !companion_matches(want, cw))
        });
        candidates.push(Candidate {
            pos,
            want: want.clone(),
            target,
            cost: cost.clone(),
            item_name,
            companion_conflict,
        });
    }
    Ok(PlanSnapshot {
        revision: session.placement.revision,
        candidates,
        layer_rank,
        primary_left,
        scope_has_blocks,
    })
}

fn notify(
    shared: &Arc<Shared>,
    host: &mut dyn ServerHost,
    player: PlayerRef,
    pause: PlacePause,
    item: Option<&str>,
) {
    let reason = auto_pause_label(pause, item);
    let color = if matches!(
        pause,
        PlacePause::LayerDone | PlacePause::Vetoed | PlacePause::Protected
    ) {
        YELLOW
    } else if matches!(
        pause,
        PlacePause::OutOfReach | PlacePause::NoCandidate | PlacePause::Busy
    ) {
        GRAY
    } else {
        RED
    };
    let mut msg = colored(
        tr1("msg.auto_paused", "[Auto-place paused] %s", reason),
        color,
    );
    if let Some(btn) = pause_button(pause) {
        msg = msg.append(s(" ")).append(btn);
    }
    let _ = player.tell(host, msg);
}

fn pause_button(pause: PlacePause) -> Option<mod_api::Text> {
    use crate::text::{run_button, tr0};
    match pause {
        PlacePause::MissingItem | PlacePause::OnlySpecialItems => Some(run_button(
            tr0("msg.auto_btn_materials", "[Materials]"),
            "/schem materials".to_string(),
            YELLOW,
        )),
        PlacePause::OutOfReach | PlacePause::LayerDone | PlacePause::NoCandidate => Some(run_button(
            tr0("msg.auto_btn_layers", "[Layers]"),
            "/schem layer".to_string(),
            YELLOW,
        )),
        _ => None,
    }
}

/// World probes + atomic commits with **no** `Store` guard alive.
#[allow(clippy::too_many_lines)]
fn execute(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    snap: &PlanSnapshot,
    burst: u32,
    reach: f64,
    sound_on: bool,
) -> TickOutcome {
    let (Some(eye), Some(level), border, infinite) = ({
        let read: &dyn Host = &*host;
        (
            player.entity().eye_position(read),
            player.level(read),
            player.level(read).and_then(|lv| lv.world_border(read)),
            player.has_infinite_materials(read).unwrap_or(false),
        )
    }) else {
        return TickOutcome {
            placed: 0,
            pause: Some((PlacePause::Unloaded, None)),
        };
    };
    let mut probes = 0usize;
    let mut placed = 0u32;
    let mut last_pause: Option<(PlacePause, Option<String>)> = None;
    let mut saw_missing = false;
    let mut saw_in_scope = snap.candidates.is_empty();
    let mut saw_out_of_reach = false;
    let mut inventory: Option<Vec<(u32, ItemKey, u32, bool)>> = None;
    let mut inv_dirty = true;

    for cand in &snap.candidates {
        if placed >= burst || probes >= MAX_AUTO_PROBES {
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

        // Immutable read scope A: live target classification + companion cells. Ends before any
        // `&mut dyn ServerHost` hook (`update_from_neighbour_shapes`, `player_place_canceled`).
        {
            let read: &dyn Host = &*host;
            let got = level.block_state(read, pos);
            if got.is_none() {
                last_pause = Some((PlacePause::Unloaded, None));
                continue;
            }
            match classify_with(&read.block_states(), cand.target, false, got) {
                CellStatus::Placed | CellStatus::Wrong => {
                    // Never break or overwrite an already placed or wrong block.
                    saw_in_scope = true;
                    continue;
                }
                CellStatus::Unknown => {
                    last_pause = Some((PlacePause::Unloaded, None));
                    continue;
                }
                CellStatus::Missing => {}
            }
            saw_missing = true;

            if cand.companion_conflict {
                last_pause = Some((PlacePause::Obstructed, None));
                continue;
            }
            if let Err(pause) =
                check_companions(read, level, pos, &cand.want, want_game, eye, reach, border)
            {
                if pause == PlacePause::OutOfReach {
                    saw_out_of_reach = true;
                }
                last_pause = Some((pause, None));
                continue;
            }
        }

        let fitted = match level.update_from_neighbour_shapes(host, pos, want_game) {
            Ok(st) => st,
            Err(_) => {
                last_pause = Some((PlacePause::Unloaded, None));
                continue;
            }
        };

        // Immutable read scope B: block-entity / survival / obstruction / support / pristine items.
        let (support, face, consumption) = {
            let read: &dyn Host = &*host;
            if read.block_states().has_block_entity(fitted) == Some(true) {
                last_pause = Some((PlacePause::UnsupportedBlock, cand.item_name.clone()));
                continue;
            }
            match level.can_survive(read, pos, fitted) {
                Ok(true) => {}
                Ok(false) => {
                    last_pause = Some((PlacePause::CannotSurvive, None));
                    continue;
                }
                Err(_) => {
                    last_pause = Some((PlacePause::Unloaded, None));
                    continue;
                }
            }
            match level.is_unobstructed(read, pos, fitted) {
                Ok(true) => {}
                Ok(false) => {
                    last_pause = Some((PlacePause::Obstructed, None));
                    continue;
                }
                Err(_) => {
                    last_pause = Some((PlacePause::Unloaded, None));
                    continue;
                }
            }
            let Some((support, face)) = pick_support(read, level, pos, eye, reach) else {
                last_pause = Some((PlacePause::NoSupportFace, None));
                continue;
            };
            if !within_reach(eye, pos, support, reach) {
                saw_out_of_reach = true;
                last_pause = Some((PlacePause::OutOfReach, None));
                continue;
            }

            if inv_dirty || inventory.is_none() {
                inventory = Some(snapshot_stacks(read, player, key));
                inv_dirty = false;
            } else if let Some(inv) = &mut inventory {
                refresh_item_slots(read, player, inv, key);
            }
            let simple: Vec<(u32, u32, bool)> = inventory
                .as_ref()
                .into_iter()
                .flatten()
                .filter(|(_, k, _, _)| *k == key)
                .map(|&(slot, _, count, plain)| (slot, count, plain))
                .collect();
            let units = cand.cost.units.max(1);
            let consumption = plan_consumption(&simple, units, infinite);
            if let Consumption::Missing { plain, special } = consumption {
                let pause = if special > 0 && plain < units {
                    PlacePause::OnlySpecialItems
                } else {
                    PlacePause::MissingItem
                };
                return TickOutcome {
                    placed,
                    pause: Some((pause, cand.item_name.clone())),
                };
            }

            let click_stack = ItemStack::of(key);
            if player.may_use_item_at(read, pos, face, &click_stack) == Some(false)
                || player.may_use_item_at(read, support, opposite(face), &click_stack) == Some(false)
            {
                last_pause = Some((PlacePause::Protected, None));
                continue;
            }
            (support, face, consumption)
        };

        if host.player_place_canceled(player, pos, face, fitted) == Some(true) {
            last_pause = Some((PlacePause::Vetoed, None));
            continue;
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
            infinite,
        };
        match commit_one(host, player, level, &prep, sound_on) {
            Ok(true) => {
                placed += 1;
                inv_dirty = true;
                saw_in_scope = true;
            }
            Ok(false) => {
                last_pause = Some((PlacePause::Busy, None));
            }
            Err((pause, item)) => {
                inv_dirty = true;
                last_pause = Some((pause, item.or_else(|| cand.item_name.clone())));
                if matches!(pause, PlacePause::Vetoed | PlacePause::Protected) {
                    break;
                }
            }
        }
    }

    // Distinguish "everything in these layers is placed" from "cells remain outside reach".
    let primary_done = snap.layer_rank.len() == 1
        && snap.primary_left == Some(false)
        && !saw_missing
        && placed == 0;
    let scope_incomplete = snap.scope_has_blocks && snap.primary_left != Some(false);
    let pause = if placed > 0 && placed >= burst {
        None
    } else if primary_done || (!scope_incomplete && !saw_missing && placed == 0) {
        Some((PlacePause::LayerDone, None))
    } else if let Some(p) = last_pause {
        if saw_out_of_reach && !matches!(p.0, PlacePause::MissingItem | PlacePause::OnlySpecialItems) {
            Some((PlacePause::OutOfReach, None))
        } else {
            Some(p)
        }
    } else if saw_in_scope || !saw_missing {
        Some((PlacePause::OutOfReach, None))
    } else {
        Some((PlacePause::NoCandidate, None))
    };
    TickOutcome { placed, pause }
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
                Some(GameMode::Survival | GameMode::Creative) | None => {}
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
            tx_host.player_award_stat(player, StatType::Used, id, *amount);
        }
        Ok(())
    });

    match result {
        Ok(()) => {
            if let Some(living) = host.living(player.entity()) {
                host.living_swing(living, Hand::Main, true);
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

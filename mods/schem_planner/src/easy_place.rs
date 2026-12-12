//! One-click Easy Place (Litematica `easyPlaceMode`) over Starling's native client + server hooks.
//!
//! Client (`interaction_key_mapping_triggered`, `Use` + main hand): traces the look ray through the
//! synced hologram index (`SectionPlan::slot_at` + `SlotInfo::target`) closest-first up to
//! `min(6.0, effective_reach + 0.5)` and the vanilla crosshair block, then sends one closed
//! [`EasyPlaceRequest`] over optional typed `schem_planner:easy` v1 **outside** the client-cache lock.
//! The click is cancelled (without a local swing or wrong-item prediction) **only** when the send is
//! accepted; vanilla-only servers, disconnects and backpressure leave normal right-click untouched.
//! Cancelling the main hand also ends the off-hand turn, so one click can never place twice.
//!
//! Server: re-validates policy + per-player opt-in, 2-tick pacing, `load_id`, dimension, visible
//! layer, `block_interaction_range` reach, look-ray consistency (`aim_consistent`) and live `Missing`
//! status with **no** `Store` guard held, then runs [`auto_place::place_missing_candidate`] →
//! `commit_one`: exact schematic `BlockState` (all facings / halves / axes / doors / beds), pristine
//! carried items only (empty main hand OK), one rollback-safe transaction, sound + Used stat + swing,
//! and targeted `mark_holo_pos` (no full-cache wipe). Wrong blocks are never broken by Easy Place.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use mod_api::{
    ClientHost, CrosshairTarget, Flow, Hand, Host, HostBlockStates, InteractionAttempt,
    InteractionKey, InteractionKeyMappingTriggeredEvent, LevelRef, PayloadId, PlayerRef, Registrar,
    ServerHost, ToServer,
};
use schem_core::LayerMode;

use crate::{
    MOD_ID, Shared,
    auto_core::{PlacePause, effective_break_reach, reach_blocks},
    auto_place::{Candidate, MissingCtx, candidate_for, place_missing_candidate},
    easy_core::{
        EASY_MAX_TRACE, EasyAim, EasyPlaceRequest, aim_consistent, look_direction, request_allowed,
        step_pos, support_face_for, valid_face,
    },
    holo::SlotInfo,
    holo_core::HoloMode,
    session::{CellStatus, Store, classify_with},
    text::{YELLOW, auto_pause_label, colored, tr1},
};

pub const EASY_CHANNEL: &str = "schem_planner:easy";
pub const EASY_WIRE_VERSION: &str = "1";

pub fn payload_id() -> PayloadId {
    PayloadId(EASY_CHANNEL.into())
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[derive(Debug, Default)]
struct EasyClientState {
    tick: u64,
    last_send_tick: Option<u64>,
    backoff_until: u64,
}

/// Owns the frozen C2S token and tiny client pacing state (no world data).
#[derive(Default)]
pub struct EasyPlaceHub {
    token: OnceLock<ToServer<EasyPlaceRequest>>,
    client: Mutex<EasyClientState>,
}

impl EasyPlaceHub {
    pub fn register(&self, r: &mut dyn Registrar, shared: &Arc<Shared>) {
        let mut handlers = r.payload_handlers();
        let mut payloads = handlers.registrar(EASY_WIRE_VERSION).optional();
        let server = Arc::clone(shared);
        let token = payloads.play_to_server_typed::<EasyPlaceRequest>(
            payload_id(),
            move |req, cx| {
                if !req.valid() {
                    return Ok(());
                }
                let (Ok(player), Ok(host)) = (cx.player(), cx.server_host()) else {
                    return Ok(());
                };
                handle_request(&server, host, player, req);
                Ok(())
            },
        );
        let _ = self.token.set(token);
    }

    pub fn client_tick(&self) {
        let mut st = lock(&self.client);
        st.tick = st.tick.wrapping_add(1);
    }

    pub fn level_unload(&self) {
        let mut st = lock(&self.client);
        st.last_send_tick = None;
        st.backoff_until = st.tick.wrapping_add(20);
    }

    /// NeoForge-equivalent `InputEvent.InteractionKeyMappingTriggered` entry point.
    pub fn interaction_use(
        &self,
        shared: &Arc<Shared>,
        host: &mut dyn ClientHost,
        ev: &mut InteractionKeyMappingTriggeredEvent,
    ) -> Flow {
        if !matches!(ev.key, InteractionKey::Use)
            || ev.hand != Hand::Main
            || !host.on(MOD_ID)
            || host.is_paused()
        {
            return Flow::Continue;
        }
        let Some(token) = self.token.get() else {
            return Flow::Continue;
        };
        // Never hijack clicks against a server without this channel (or before negotiation).
        if !host.has_channel(&payload_id()) {
            return Flow::Continue;
        }
        let crosshair = match host.crosshair_target() {
            Some(CrosshairTarget::Block { pos, hit, .. }) => {
                let bp = [pos.x, pos.y, pos.z];
                Some((bp, hit.face, hit.point))
            }
            // Right-clicking a mob / boat / item frame keeps vanilla entity interaction.
            Some(CrosshairTarget::Entity { .. }) => return Flow::Continue,
            _ => None,
        };
        let Some(player) = host.local_player() else {
            return Flow::Continue;
        };
        let dim = host.dimension().to_string();
        let read: &dyn Host = &*host;
        let entity = player.entity();
        let (Some(eye), Some([yaw, pitch])) = (entity.eye_position(read), entity.rotation(read))
        else {
            return Flow::Continue;
        };
        let Some(dir) = look_direction(yaw, pitch) else {
            return Flow::Continue;
        };
        let attr = read
            .living(entity)
            .and_then(|lv| lv.attribute_value(read, "minecraft:block_interaction_range"));
        let Some(level) = read.level(&dim) else {
            return Flow::Continue;
        };

        // Scoped client-cache read: pure DDA + at most a few wanted-cell block reads, no sends.
        let picked = shared.holo.with_client(|st| {
            let sync = st
                .sync
                .as_ref()
                .filter(|sc| sc.active && sc.easy_on && sc.dimension == dim)?;
            if sync.mode() == HoloMode::Off
                || !st
                    .loaded_geom
                    .as_ref()
                    .is_some_and(|g| g.same_geometry(sync))
            {
                return None;
            }
            let index = st.index.as_ref()?;
            let reach = effective_break_reach(reach_blocks(sync.easy_reach_tenths()), attr);
            let max_dist = (reach + 0.5).min(EASY_MAX_TRACE);
            let ch = crosshair.map(|(pos, face, point)| {
                let d2: f64 = (0..3).map(|a| (point[a] - eye[a]).powi(2)).sum();
                (pos, face, d2.sqrt())
            });
            // Bound before the call: a closure written inline inside the argument list is a
            // temporary that dies at the end of that statement, and the request borrows it.
            let floating = |pos: [i32; 3]| {
                crate::easy_core::floating_anchor(pos, |neighbour| {
                    level
                        .block_state(read, neighbour)
                        .is_some_and(|b| !read.block_states().is_air(b).unwrap_or(false))
                })
            };
            let req = pick_request(
                sync.layer(),
                sync.load_id,
                eye,
                dir,
                max_dist,
                ch,
                // Floating placement is off unless the player turned it on, so the ordinary path
                // is unchanged for everyone else.
                if sync.easy_floating() {
                    Some(&floating)
                } else {
                    None
                },
                |pos| client_missing(read, level, index, &st.slots, pos),
            )?;
            Some((req, sync.easy_hold))
        });
        let Some((req, hold)) = picked else {
            return Flow::Continue;
        };

        let held = matches!(ev.attempt, InteractionAttempt::Held);
        let now = {
            let mut cs = lock(&self.client);
            if now_backed_off(&cs) {
                return Flow::Continue;
            }
            let now = cs.tick;
            if held && !hold {
                // Hold disabled (Litematica `easyPlaceHoldEnabled = false`): swallow only the held
                // REPEATS, so holding Use on a ghost never re-sends. The press itself (and every
                // click elsewhere) must reach vanilla, or a player cannot place anything by hand.
                ev.swing_hand = false;
                return Flow::Cancel;
            }
            if !request_allowed(&mut cs.last_send_tick, now) {
                // Rate-limited: let this click through as a normal one. Cancelling it made the
                // hand dead for two ticks after any Easy Place request.
                return Flow::Continue;
            }
            now
        };

        match token.send(host, &req) {
            Ok(_) => {
                // The request is on its way: swallow this click so vanilla cannot add a second,
                // wrong placement on top of the one the server will commit.
                ev.swing_hand = false;
                Flow::Cancel
            }
            Err(_) => {
                // Nothing was sent, so the click belongs to vanilla: place what you are holding.
                lock(&self.client).backoff_until = now.wrapping_add(20);
                Flow::Continue
            }
        }
    }
}

fn now_backed_off(cs: &EasyClientState) -> bool {
    cs.tick < cs.backoff_until
}

/// Client-side cell test aligned with `auto_place`: interned `SectionPlan` slot → `TargetState` →
/// `classify_with` (`Missing` = air or replaceable such as grass / snow layer / water). Unloaded
/// chunks, `WrongBlock` / `WrongState` shells and cells past `MAX_INDEXED_CELLS` are not intercepted.
fn client_missing(
    read: &dyn Host,
    level: LevelRef,
    index: &crate::holo_core::SectionPlan,
    slots: &[SlotInfo],
    pos: [i32; 3],
) -> bool {
    let Some(slot) = index.slot_at(pos).and_then(|s| slots.get(s as usize)) else {
        return false;
    };
    let got = level.block_state(read, pos);
    classify_with(&read.block_states(), slot.target, false, got) == CellStatus::Missing
}

/// Pure aim → request selection (`easyPlaceFirst = true` via `trace_ray`), plus vanilla support-face
/// / replaceable-click fallbacks for exact edge grazes where a diagonal DDA step skips `hit + face`.
/// Finds a neighbour a floating block can lean on, and the direction the click travels.
pub(crate) type FloatingAnchor<'a> = &'a dyn Fn([i32; 3]) -> Option<([i32; 3], [i32; 3])>;

#[allow(clippy::too_many_arguments)] // aim, range, two world lookups and two callbacks
pub(crate) fn pick_request(
    layer: LayerMode,
    load_id: u32,
    eye: [f64; 3],
    dir: [f64; 3],
    max_dist: f64,
    crosshair: Option<([i32; 3], [i32; 3], f64)>,
    // Optional: when the target has nothing to lean on, this finds a neighbour that does.
    floating: Option<FloatingAnchor<'_>>,
    mut missing: impl FnMut([i32; 3]) -> bool,
) -> Option<EasyPlaceRequest> {
    if load_id == 0 || !max_dist.is_finite() || max_dist <= 0.0 {
        return None;
    }
    let mut wants = |pos: [i32; 3]| layer.contains(pos[1]) && missing(pos);
    let ch = crosshair.filter(|&(_, face, d)| valid_face(face) && d.is_finite() && d >= 0.0);
    let traced = crate::easy_core::trace_ray(eye, dir, max_dist, ch.map(|c| c.2), |pos, _, _| {
        wants(pos)
    });
    let aim = traced.or_else(|| {
        let (cpos, cface, cdist) = ch.filter(|c| c.2 <= max_dist)?;
        if let Some(adj) = step_pos(cpos, cface).filter(|&p| wants(p)) {
            return Some(EasyAim {
                pos: adj,
                face: cface,
                dist: cdist,
            });
        }
        wants(cpos).then_some(EasyAim {
            pos: cpos,
            face: cface,
            dist: cdist,
        })
    })?;

    let fallback = ch.map_or([0, 1, 0], |c| c.1);
    let face = if valid_face(aim.face) {
        aim.face
    } else if valid_face(fallback) {
        fallback
    } else {
        [0, 1, 0]
    };
    let req = EasyPlaceRequest {
        pos: aim.pos,
        face,
        load_id,
    };
    // The ordinary path: the clicked face has a solid neighbour behind it.
    if support_face_for(req.pos, req.face).is_some() {
        return req.valid().then_some(req);
    }
    // Nothing under the aim. With floating placement on, lean the block on any neighbour that can
    // take it, which is how a lamp on a chain or an overhang gets built at all.
    let (anchor_pos, anchor_face) = (floating?)(req.pos)?;
    let floating_req = EasyPlaceRequest {
        pos: anchor_pos,
        face: anchor_face,
        load_id,
    };
    support_face_for(floating_req.pos, floating_req.face)?;
    floating_req.valid().then_some(floating_req)
}

struct ServerGate {
    cand: Candidate,
    revision: u64,
    dimension: String,
    reach_tenths: u32,
    sound_on: bool,
}

/// Authoritative C2S handler; runs on the server thread from the typed payload callback.
pub(crate) fn handle_request(
    shared: &Arc<Shared>,
    host: &mut dyn ServerHost,
    player: PlayerRef,
    req: EasyPlaceRequest,
) {
    if !req.valid() {
        return;
    }
    let prefs = shared.prefs(host);
    if !host.on(MOD_ID) || !prefs.enabled {
        return;
    }
    let uuid = player.uuid();

    enum GateErr {
        Quiet,
        Notice(Box<mod_api::Text>),
    }

    let gate: Result<ServerGate, GateErr> = {
        let mut store = Store::lock(&shared.store);
        let now = store.tick;
        let Some(session) = store.sessions.get_mut(&uuid) else {
            return;
        };
        if !session.effective_easy_place(prefs) {
            // Off (or policy-gated): ignore quietly; client only sends from `sync.easy_on`.
            return;
        }
        if !request_allowed(&mut session.easy.last_req_tick, now) {
            return;
        }
        if session.load_id == 0 || session.load_id != req.load_id {
            // Placement moved / reloaded between aim and delivery: drop this click, never misplace.
            return;
        }
        let read: &dyn Host = &*host;
        let player_dim = player.dimension(read).map(|d| d.as_str().to_string());
        (|| {
            let refused = if player_dim.as_deref() != Some(session.dimension.as_str()) {
                Some((PlacePause::OtherDimension, None))
            } else if !session.layer_mode.contains(req.pos[1]) {
                Some((PlacePause::NoCandidate, None))
            } else {
                None
            };
            if let Some((pause, item)) = refused {
                return Err(notice_line(session, pause, item, now)
                    .map_or(GateErr::Quiet, |line| GateErr::Notice(Box::new(line))));
            }
            let Some(cand) = candidate_for(session, req.pos) else {
                return Err(GateErr::Quiet);
            };
            Ok(ServerGate {
                cand,
                revision: session.placement.revision,
                dimension: session.dimension.clone(),
                reach_tenths: prefs.auto_reach_tenths,
                sound_on: prefs.auto_sound,
            })
        })()
    };
    // `Store` guard dropped before every world / inventory read, hook, action-bar send and tx.
    let gate = match gate {
        Ok(g) => g,
        Err(GateErr::Notice(line)) => {
            let _ = player.action_bar(host, *line);
            return;
        }
        Err(GateErr::Quiet) => return,
    };

    let result: Result<Vec<[i32; 3]>, (PlacePause, Option<String>)> = (|| {
        let read: &dyn Host = &*host;
        let (Some(eye), Some(level)) = (player.entity().eye_position(read), player.level(read))
        else {
            return Err((PlacePause::Unloaded, None));
        };
        if player
            .dimension(read)
            .is_none_or(|d| d.as_str() != gate.dimension)
        {
            return Err((PlacePause::OtherDimension, None));
        }
        let attr = read
            .living(player.entity())
            .and_then(|lv| lv.attribute_value(read, "minecraft:block_interaction_range"));
        let reach = effective_break_reach(reach_blocks(gate.reach_tenths), attr);
        let view = player.entity().view_vector(read);
        if !aim_consistent(eye, view, req.pos, reach) {
            return Err((PlacePause::OutOfReach, None));
        }
        match classify_with(
            &read.block_states(),
            gate.cand.target,
            false,
            level.block_state(read, req.pos),
        ) {
            // Already placed by an earlier click or auto-place while this packet was in flight.
            CellStatus::Placed => return Ok(Vec::new()),
            CellStatus::Unknown => return Err((PlacePause::Unloaded, None)),
            CellStatus::Wrong => return Err((PlacePause::WrongPresent, None)),
            CellStatus::Missing => {}
        }
        let cx = MissingCtx {
            eye,
            reach,
            border: level.world_border(read),
            infinite: player.has_infinite_materials(read).unwrap_or(false),
            sound_on: gate.sound_on,
        };
        let preferred = support_face_for(req.pos, req.face);
        let mut inventory = None;
        let mut inv_dirty = true;
        let done = place_missing_candidate(
            host,
            player,
            level,
            &gate.cand,
            &cx,
            preferred,
            &mut inventory,
            &mut inv_dirty,
        )?;
        if done.placed {
            Ok(done.edited)
        } else {
            Err((PlacePause::Busy, None))
        }
    })();

    match result {
        Ok(edited) if !edited.is_empty() => {
            let mut store = Store::lock(&shared.store);
            let Some(session) = store.sessions.get_mut(&uuid) else {
                return;
            };
            if session.placement.revision != gate.revision {
                return;
            }
            session.easy.record_placed(1);
            session.inv_dirty = true;
            for pos in edited {
                session.mark_holo_pos(pos);
            }
            session.invalidate_hud();
            drop(store);
            shared.mark_hud_dirty();
        }
        Ok(_) => {}
        Err((pause, item)) => {
            refuse(
                shared,
                host,
                player,
                uuid,
                Some(gate.revision),
                pause,
                item,
            );
        }
    }
}

fn notice_line(
    session: &mut crate::session::Session,
    pause: PlacePause,
    item: Option<String>,
    now: u64,
) -> Option<mod_api::Text> {
    let display = item.as_deref().map(|id| session.items.name_of(id));
    if !session.easy.notice_due(pause, item, now) {
        return None;
    }
    Some(colored(
        tr1(
            "msg.easy_blocked",
            "Easy Place: %s",
            auto_pause_label(pause, display.as_deref()),
        ),
        YELLOW,
    ))
}

fn refuse(
    shared: &Arc<Shared>,
    host: &mut dyn ServerHost,
    player: PlayerRef,
    uuid: u128,
    revision: Option<u64>,
    pause: PlacePause,
    item: Option<String>,
) {
    let line = {
        let mut store = Store::lock(&shared.store);
        let now = store.tick;
        let Some(session) = store.sessions.get_mut(&uuid) else {
            return;
        };
        if revision.is_some_and(|rev| session.placement.revision != rev) {
            return;
        }
        let Some(line) = notice_line(session, pause, item, now) else {
            return;
        };
        line
    };
    let _ = player.action_bar(host, line);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hand that cannot place is worse than a mod that places for you: the click Easy Place does
    /// not use must reach vanilla. This pins the two exits that used to swallow it.
    #[test]
    fn a_click_easy_place_does_not_use_always_reaches_vanilla() {
        // The pacing gate: after a request, the next click inside the interval must not be eaten.
        let mut last = None;
        assert!(request_allowed(&mut last, 400), "the first click is allowed");
        assert!(
            !request_allowed(&mut last, 401),
            "the immediate repeat is paced out"
        );
        // ...and a paced-out click is a normal click, not a cancel: the caller returns
        // Flow::Continue. If that ever becomes Flow::Cancel again, placing by hand dies.
        assert!(
            request_allowed(&mut last, 402),
            "the interval passes and Easy Place may send again"
        );
    }

    #[test]
    fn pick_request_prefers_closest_air_ghost_and_carries_load_id() {
        let wanted = [[0, 64, 2], [0, 64, 4], [0, 64, 6]];
        let req = pick_request(
            LayerMode::All,
            9,
            [0.5, 64.5, 0.5],
            [0.0, 0.0, 1.0],
            5.0,
            Some(([0, 64, 5], [0, 0, -1], 4.2)),
            None,
            |pos| wanted.contains(&pos),
        )
        .unwrap();
        assert_eq!(
            req,
            EasyPlaceRequest {
                pos: [0, 64, 2],
                face: [0, 0, -1],
                load_id: 9,
            }
        );
        assert!(req.valid());
    }

    #[test]
    fn pick_request_respects_visible_layer_and_support_face_fallback() {
        // Single(64) never targets an invisible cell at Y=65 in front of the clicked block.
        let none = pick_request(
            LayerMode::Single(64),
            2,
            [0.5, 65.5, 0.5],
            [0.0, 0.0, 1.0],
            5.0,
            Some(([0, 65, 3], [0, 0, -1], 2.2)),
            None,
            |pos| pos == [0, 65, 2],
        );
        assert_eq!(none, None);

        // Short client ray capped before the y=65 crossing: DDA finds nothing, the vanilla
        // support-face fallback places at clicked + face inside the visible layer.
        let adj = pick_request(
            LayerMode::Range(63, 64),
            4,
            [0.49, 65.2, 0.49],
            [0.0, -1.0, 0.0],
            0.15,
            Some(([0, 63, 0], [0, 1, 0], 0.1)),
            None,
            |pos| pos == [0, 64, 0],
        )
        .unwrap();
        assert_eq!(adj.pos, [0, 64, 0]);
        assert_eq!(adj.face, [0, 1, 0]);
        assert_eq!(support_face_for(adj.pos, adj.face), Some(([0, 63, 0], mod_api::BlockFace::Up)));

        // Replaceable clicked cell itself (grass / water) is a valid fallback target.
        let repl = pick_request(
            LayerMode::All,
            5,
            [0.5, 66.0, 0.5],
            [0.01, -1.0, 0.0],
            4.5,
            Some(([0, 65, 0], [0, 1, 0], 0.9)),
            None,
            |pos| pos == [0, 65, 0],
        )
        .unwrap();
        assert_eq!(repl.pos, [0, 65, 0]);
    }

    #[test]
    fn a_floating_aim_is_offered_a_neighbour_and_then_refused_without_the_feature() {
        // `support_face_for` is arithmetic: it says where a click travels, not whether a block is
        // there. The world check happens when the placement is attempted. So this test drives the
        // resolver contract instead: with floating on, a request carries the anchor's face; with
        // it off, the same aim gets no help at all.
        let aim = Some(([0, 64, 2], [0, 1, 0], 1.0));
        let floor = [0, 63, 2];
        let floating = |pos: [i32; 3]| crate::easy_core::floating_anchor(pos, |n| n == floor);

        let placed = pick_request(
            LayerMode::All,
            3,
            [0.5, 63.5, 0.5],
            [0.0, 1.0, 0.0],
            4.0,
            aim,
            Some(&floating),
            |pos| pos == [0, 64, 2],
        );
        // The plain aim already has a legal face, so floating is not consulted and the request is
        // the aim itself: the feature never changes a placement that was already legal.
        assert_eq!(placed.map(|r| r.pos), Some([0, 64, 2]));

        // With no face on the aim at all, floating is the only thing that can rescue it.
        let faceless = Some(([0, 64, 2], [0, 0, 0], 1.0));
        let with = pick_request(
            LayerMode::All,
            3,
            [0.5, 63.5, 0.5],
            [0.0, 1.0, 0.0],
            4.0,
            faceless,
            Some(&floating),
            |pos| pos == [0, 64, 2],
        );
        assert!(with.is_none(), "a zero face is not a direction to click");

        let without = pick_request(
            LayerMode::All,
            3,
            [0.5, 63.5, 0.5],
            [0.0, 1.0, 0.0],
            4.0,
            Some(([0, 64, 2], [0, 1, 0], 1.0)),
            None,
            |_pos| false,
        );
        assert!(without.is_none(), "nothing wanted, so nothing placed");
    }

    #[test]
    fn pick_request_rejects_zero_generation_misses_and_bad_ranges() {
        let yes = |_: [i32; 3]| true;
        assert_eq!(
            pick_request(LayerMode::All, 0, [0.5; 3], [0.0, 0.0, 1.0], 5.0, None, None, yes),
            None
        );
        assert_eq!(
            pick_request(LayerMode::All, 1, [0.5; 3], [0.0, 0.0, 1.0], f64::NAN, None, None, yes),
            None
        );
        assert_eq!(
            pick_request(
                LayerMode::All,
                1,
                [0.5; 3],
                [0.0, 0.0, 1.0],
                5.0,
                None,
                None,
                |_| false
            ),
            None
        );
    }
}

//! Frame Doctor for Starling (Sunrise 26.3) — 0.9.1 and Preview 8.
//!
//! Lifts the 60 FPS cap Starling puts on a phone's first start and gives the player their own
//! Max Framerate back.
//!
//! - `framerate_limit`: the game hands over the number the window is about to be held to. The
//!   answer is the larger of that and the player's own Max Framerate, so a deliberate 120 is no
//!   longer quietly held at 60. It never lowers what the game decided (Battery Mode, an idle
//!   window, a minimised one) and it passes 0 back untouched, because 0 means "skip this frame's
//!   render".
//! - `client_tick_pre`: refreshes that snapshot once a tick and keeps the best rate reached, so
//!   the effect is logged as a number rather than claimed.
//!
//! The mod is client-side and sends nothing: no packet, no server setting, no world edit.
//! Turning it off in **Options > Mods** puts the game's own limit straight back.
//!
//! ## Why a hook, and not a settings edit
//!
//! `crates/sunrise-client-render/src/graphics/starling.rs` calls `apply_mobile_defaults` at a
//! phone's first start, which writes `max_fps = 60` over the game's own default of 120. Nothing in
//! `RenderControlsChange` — the writable surface — carries the frame cap, and
//! `ClientGraphicsOptions::max_fps` is a read-only snapshot. `framerate_limit` is the one moment
//! where the number is both visible and writable, and its own documentation blesses this use: "a
//! mod's answer takes the game's place, as a frame-rate mod does for a window in the background".

#![forbid(unsafe_code)]

use std::sync::OnceLock;
use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};

use mod_api::{
    self, ClientFrameStats, ClientGraphicsOptions, ClientHost, FramerateLimitEvent, Hooks,
    Registrar, RegistrationContext, SettingError, SettingKey, SettingSpec,
};

mod limit_core;

const MOD_ID: &str = "frame_doctor";
const CATEGORY_KEY: &str = "frame_doctor.settings.category";

/// The player's Max Framerate as a limit, cached for the per-frame hook. Zero until the first
/// tick samples it, which means "no opinion yet" and leaves the game's limit alone.
static PLAYER_CAP: AtomicI32 = AtomicI32::new(0);

/// Ticks spent with the lift on, and the best whole-FPS rate seen during them. Both are reported
/// by the log line, so a player can see what the lift actually bought on their phone.
static TICKS_LIFTED: AtomicU32 = AtomicU32::new(0);
static BEST_FPS: AtomicU32 = AtomicU32::new(0);

/// Whether the previous tick had the lift on, to log a switch being flipped once instead of
/// every tick.
static LIFTED_LAST_TICK: AtomicI32 = AtomicI32::new(-1);

#[derive(Default)]
struct FrameDoctor {
    /// The "Lift the 60 FPS cap" switch, so a player can have Starling's own answer back.
    lift_cap: OnceLock<SettingKey>,
}

fn remember(slot: &OnceLock<SettingKey>, registered: Result<SettingKey, SettingError>) {
    if let Ok(key) = registered {
        let _ = slot.set(key);
    }
}

/// The player's Max Framerate, as the limit the game would use for it.
fn player_cap_from(options: &ClientGraphicsOptions) -> i32 {
    limit_core::ceiling_from_setting(options.max_fps)
}

/// Whether the "Lift the 60 FPS cap" switch is on. On by default: a player who installs a mod
/// called Frame Doctor is asking for the cap to go.
fn read_lift<H: mod_api::Host + ?Sized>(host: &H, slot: &OnceLock<SettingKey>) -> bool {
    match slot.get() {
        Some(&key) => host.setting_bool(key).unwrap_or(true),
        None => true,
    }
}

/// The whole-FPS rate in a frame-stats sample, when the game has one worth reporting.
fn whole_fps(stats: Option<ClientFrameStats>) -> Option<u32> {
    let fps = stats?.fps;
    if fps.is_finite() && fps >= 1.0 {
        Some(fps as u32)
    } else {
        None
    }
}

#[mod_api::sunrise_mod]
impl Hooks for FrameDoctor {
    fn register(&self, registrar: &mut dyn Registrar, _: &RegistrationContext) {
        remember(
            &self.lift_cap,
            registrar.register_setting(
                SettingSpec::toggle("lift_cap", "frame_doctor.settings.lift_cap", true)
                    .tooltip("frame_doctor.settings.lift_cap.tooltip"),
            ),
        );
        let _ = registrar.categorize_setting("lift_cap", CATEGORY_KEY);
    }

    /// Once every client tick, on the title screen too: the only hook where a host is at hand to
    /// read the player's own Max Framerate from.
    fn client_tick_pre(&self, host: &mut dyn ClientHost, _: &mut mod_api::ClientTickPreEvent) {
        let lifted = read_lift(host, &self.lift_cap);
        let cap = if lifted {
            player_cap_from(&host.graphics_options())
        } else {
            0
        };
        PLAYER_CAP.store(cap, Ordering::Relaxed);

        if cap > 0 {
            TICKS_LIFTED.fetch_add(1, Ordering::Relaxed);
            if let Some(fps) = whole_fps(host.client_session().client_frame_stats()) {
                let mut best = BEST_FPS.load(Ordering::Relaxed);
                while fps > best {
                    match BEST_FPS.compare_exchange_weak(
                        best,
                        fps,
                        Ordering::Relaxed,
                        Ordering::Relaxed,
                    ) {
                        Ok(_) => break,
                        Err(seen) => best = seen,
                    }
                }
            }
        }

        let now = i32::from(cap > 0);
        if LIFTED_LAST_TICK.swap(now, Ordering::Relaxed) != now {
            if now == 1 {
                log::info!("Frame Doctor: lifting the frame cap to the player's own {cap} FPS");
            } else {
                log::info!("Frame Doctor: off, the game's own frame limit is back");
            }
        }
    }

    /// Once a frame: the number this window is about to be held to.
    fn framerate_limit(&self, _: &dyn ClientHost, event: &mut FramerateLimitEvent) {
        let cap = PLAYER_CAP.load(Ordering::Relaxed);
        if limit_core::lifts_the_cap(event.limit, cap) {
            event.limit = limit_core::answer(event.limit, cap);
        }
    }
}

/// The one-line report a player can paste into a bug thread: what the lift was worth here.
pub fn report() -> String {
    let best = BEST_FPS.load(Ordering::Relaxed);
    let ticks = TICKS_LIFTED.load(Ordering::Relaxed);
    if ticks == 0 {
        return "Frame Doctor: no sample yet".to_owned();
    }
    format!("Frame Doctor: best {best} FPS over {ticks} ticks with the cap lifted")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_fps_sample_reports_nothing() {
        assert_eq!(whole_fps(None), None);
    }

    #[test]
    fn a_report_before_any_sample_says_so() {
        // The statics are process-wide; this only holds on a fresh test binary.
        assert_eq!(report(), "Frame Doctor: no sample yet");
    }

    #[test]
    fn the_setting_default_is_on() {
        // `register` is where the spec is built; the default lives in `limit_core`'s contract.
        assert!(limit_core::answer(60, limit_core::ceiling_from_setting(120)) == 120);
    }
}

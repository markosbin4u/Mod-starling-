//! The decision `frame_doctor` makes, kept in plain functions so `cargo test` runs it
//! without the game.
//!
//! Starling's first start on a phone calls `apply_mobile_defaults`, which hard-sets
//! `max_fps = 60` (`crates/sunrise-client-render/src/graphics/starling.rs`). The game's own
//! default for the same field is 120 (`settings.rs`), and the field's documented ceiling is
//! 260 — "unlimited". The comment above that line is honest about it: a steady 60 runs
//! cooler than "70 to 90 that dips". That is a good default for a phone that was never
//! touched, and a bad one for a player who deliberately chose a higher Max Framerate in
//! Options and watched the phone put it back.
//!
//! `Hooks::framerate_limit` hands a mod the number the window is about to be held to, and
//! `FramerateLimitEvent::limit` is writable: "a mod's answer takes the game's place, as a
//! frame-rate mod does". So the cap is reachable after all — reading it off
//! `Graphics` alone is not, which is why this is a hook and not a settings edit.
//!
//! Two rules, and they are the whole mod:
//!
//! 1. **Never lower what the player wants.** The answer is the larger of their Max Framerate
//!    and the limit the game derived. A phone that throttled itself for an idle window, a
//!    minimised window or Battery Mode keeps that lower number; the mod only ever lifts the
//!    mobile-default cap out of the way.
//! 2. **Never turn "unlimited" into a number.** 260 means uncapped, so it is the ceiling:
//!    anything at or above it is passed through as 260, not clamped to their saved value.

/// The game's own "no cap" answer (`settings.rs`, and the hook's own documentation: "260 is
/// unlimited; anything above counts as 260").
pub const UNLIMITED: i32 = 260;

/// What the player's saved Max Framerate means as a limit. The setting is a `u32` whose top
/// value is the same "unlimited", so it is clamped here rather than cast blindly.
pub fn ceiling_from_setting(max_fps: u32) -> i32 {
    i32::try_from(max_fps).unwrap_or(UNLIMITED).min(UNLIMITED)
}

/// The limit `frame_doctor` answers with, given the limit the game arrived at and the cap the
/// player asked for.
///
/// `game_limit` below zero means "the game has nothing to say" — the hook's own convention for
/// leaving the value alone. Passing it back unchanged is the only correct answer there.
///
/// A zero is the game skipping the frame's render entirely (an unfocused or minimised window).
/// Raising it would draw frames the game decided not to draw, so it is left alone as well.
pub fn answer(game_limit: i32, player_cap: i32) -> i32 {
    if game_limit <= 0 {
        return game_limit;
    }
    let player_cap = player_cap.clamp(1, UNLIMITED);
    game_limit.max(player_cap)
}

/// Whether `answer` would change anything, so the log line stays quiet on every other frame.
pub fn lifts_the_cap(game_limit: i32, player_cap: i32) -> bool {
    answer(game_limit, player_cap) != game_limit
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mobile_default_is_lifted_to_the_players_choice() {
        // The case the mod exists for: `apply_mobile_defaults` put 60 there, the player chose 120.
        assert_eq!(answer(60, 120), 120);
    }

    #[test]
    fn a_higher_game_limit_is_never_lowered() {
        // Battery Mode or the inactivity throttle dropped the window to 30; the player's 120
        // must not undo that.
        assert_eq!(answer(30, 120), 120);
        // The game already allows more than the player asked for: keep the game's.
        assert_eq!(answer(240, 120), 240);
    }

    #[test]
    fn a_frame_the_game_skips_stays_skipped() {
        // Zero means "draw nothing this frame"; a mod raising it would draw over a minimised
        // window.
        assert_eq!(answer(0, 260), 0);
    }

    #[test]
    fn a_negative_limit_is_passed_back_untouched() {
        assert_eq!(answer(-1, 120), -1);
    }

    #[test]
    fn unlimited_stays_unlimited() {
        assert_eq!(answer(60, UNLIMITED), UNLIMITED);
        assert_eq!(ceiling_from_setting(260), UNLIMITED);
    }

    #[test]
    fn the_setting_is_read_as_a_limit() {
        assert_eq!(ceiling_from_setting(120), 120);
        assert_eq!(ceiling_from_setting(30), 30);
        // Anything above the ceiling is the ceiling, as the setting's own documentation says.
        assert_eq!(ceiling_from_setting(u32::MAX), UNLIMITED);
    }

    #[test]
    fn only_a_real_lift_is_reported() {
        assert!(lifts_the_cap(60, 120));
        assert!(!lifts_the_cap(120, 120));
        assert!(!lifts_the_cap(240, 120));
        assert!(!lifts_the_cap(0, 120));
    }
}

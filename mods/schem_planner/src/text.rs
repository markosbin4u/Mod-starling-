//! Localized `Text` builders (EN fallback + `en_us` / `ar_sa` tables) and tappable chat buttons.
//!
//! Every `tr0..tr8` call passes exactly N arguments for N `%s` placeholders;
//! `tools/test_tooling.py` checks key presence and `%s` arity across Rust, `en_us.json`
//! and `ar_sa.json` so a missing Arabic placeholder can never ship.

use std::fmt::Display;

use mod_api::text::TextClick;
use mod_api::{Text, TextHover};
use schem_core::placement::LayerMode;
use schem_core::plan::MaterialSort;
use schem_core::transform::Mirror;

pub const GOLD: &str = "gold";
pub const AQUA: &str = "aqua";
pub const GREEN: &str = "green";
pub const YELLOW: &str = "yellow";
pub const GRAY: &str = "gray";
pub const RED: &str = "red";
pub const WHITE: &str = "white";

/// Plain literal from any displayable scalar (`u64`, `i32`, `&str`, `String`, ...).
pub fn s(value: impl Display) -> Text {
    Text::literal(value.to_string())
}

pub fn tr(key: &str, fallback: &str, args: Vec<Text>) -> Text {
    Text::translate_with_fallback(format!("schem_planner.{key}"), fallback, args)
}

/// A `Text` for a key that already carries its full `schem_planner.` prefix.
///
/// `tr` adds the prefix, so passing a full key through it doubles it: `schem_planner.ui.load`
/// went to the game as `schem_planner.schem_planner.ui.load`, missed, and the screen drew the
/// raw key. The `ui.*` family is spelled out in the language files with its prefix, so it comes
/// through here instead.
pub fn ui(key: &str, fallback: &str) -> Text {
    Text::translate_with_fallback(key.to_string(), fallback, Vec::new())
}

/// A `ui.*` key with `%s` arguments, by the same rule as [`ui`]: the key already carries its
/// prefix, so it must not go through `tr`.
pub fn ui_args(key: &str, fallback: &str, args: Vec<Text>) -> Text {
    Text::translate_with_fallback(key.to_string(), fallback, args)
}

pub fn tr0(key: &str, fallback: &str) -> Text {
    tr(key, fallback, Vec::new())
}

pub fn tr1(key: &str, fallback: &str, a: Text) -> Text {
    tr(key, fallback, vec![a])
}

pub fn tr2(key: &str, fallback: &str, a: Text, b: Text) -> Text {
    tr(key, fallback, vec![a, b])
}

pub fn tr3(key: &str, fallback: &str, a: Text, b: Text, c: Text) -> Text {
    tr(key, fallback, vec![a, b, c])
}

pub fn tr4(key: &str, fallback: &str, a: Text, b: Text, c: Text, d: Text) -> Text {
    tr(key, fallback, vec![a, b, c, d])
}

pub fn tr5(key: &str, fallback: &str, a: Text, b: Text, c: Text, d: Text, e: Text) -> Text {
    tr(key, fallback, vec![a, b, c, d, e])
}

#[allow(clippy::too_many_arguments)] // positional tr0..=tr10 placeholder helpers
pub fn tr6(key: &str, fallback: &str, a: Text, b: Text, c: Text, d: Text, e: Text, f: Text) -> Text {
    tr(key, fallback, vec![a, b, c, d, e, f])
}

#[allow(clippy::too_many_arguments)] // positional tr0..=tr10 placeholder helpers
pub fn tr7(key: &str, fallback: &str, a: Text, b: Text, c: Text, d: Text, e: Text, f: Text, g: Text) -> Text {
    tr(key, fallback, vec![a, b, c, d, e, f, g])
}

#[allow(clippy::too_many_arguments)]
pub fn tr9(
    key: &str,
    fallback: &str,
    a: Text,
    b: Text,
    c: Text,
    d: Text,
    e: Text,
    f: Text,
    g: Text,
    h: Text,
    i: Text,
) -> Text {
    tr(key, fallback, vec![a, b, c, d, e, f, g, h, i])
}

#[allow(clippy::too_many_arguments)]
pub fn tr10(
    key: &str,
    fallback: &str,
    a: Text,
    b: Text,
    c: Text,
    d: Text,
    e: Text,
    f: Text,
    g: Text,
    h: Text,
    i: Text,
    j: Text,
) -> Text {
    tr(key, fallback, vec![a, b, c, d, e, f, g, h, i, j])
}

// Completes the positional tr0..=tr10 family; exercised by translation-order unit tests.
#[allow(clippy::too_many_arguments, dead_code)]
pub fn tr8(
    key: &str,
    fallback: &str,
    a: Text,
    b: Text,
    c: Text,
    d: Text,
    e: Text,
    f: Text,
    g: Text,
    h: Text,
) -> Text {
    tr(key, fallback, vec![a, b, c, d, e, f, g, h])
}

pub fn colored(mut text: Text, color: &str) -> Text {
    // `TextStyle` is `#[non_exhaustive]`, so cross-crate code mutates public fields on `Text`
    // instead of struct-literal update syntax (the pattern Starling's own native tests use).
    text.style.color = Some(color.to_string());
    text
}

pub fn heading(mut text: Text) -> Text {
    text.style.color = Some(GOLD.to_string());
    text.style.bold = Some(true);
    text
}

/// Tappable chat button running an internally built `/schem ...` command line.
pub fn run_button(mut label: Text, command: String, color: &str) -> Text {
    let hint = command.clone();
    label.style.color = Some(color.to_string());
    label.style.bold = Some(true);
    label.style.click = Some(TextClick::RunCommand(command));
    label.style.hover = Some(TextHover::Text(Box::new(s(hint))));
    label
}

/// Tappable chat button copying `value` (e.g. the on-device schematics folder) to the clipboard.
pub fn copy_button(mut label: Text, value: &str) -> Text {
    label.style.color = Some(AQUA.to_string());
    label.style.bold = Some(true);
    label.style.underlined = Some(true);
    label.style.click = Some(TextClick::CopyToClipboard(value.to_string()));
    label.style.hover = Some(TextHover::Text(Box::new(s(value))));
    label
}

/// Joins components with one literal space so LTR buttons stay separated in RTL chat.
pub fn row(parts: Vec<Text>) -> Text {
    let mut out = Text::literal("");
    for (i, part) in parts.into_iter().enumerate() {
        if i > 0 {
            out = out.append(s(" "));
        }
        out = out.append(part);
    }
    out
}

/// Char-boundary-safe shortening for narrow phone sidebars (never splits an Arabic UTF-8 scalar).
pub fn truncate_chars(text: &str, max_chars: usize) -> String {
    let mut chars = text.chars();
    let head: String = chars.by_ref().take(max_chars).collect();
    if chars.next().is_some() && max_chars > 0 {
        let mut cut: String = head.chars().take(max_chars - 1).collect();
        cut.push('…');
        cut
    } else {
        head
    }
}

pub fn layer_label(mode: LayerMode) -> Text {
    match mode {
        LayerMode::All => tr0("msg.layer.all", "All layers"),
        LayerMode::Single(y) => tr1("msg.layer.single", "Single Y=%s", s(y)),
        LayerMode::Above(y) => tr1("msg.layer.above", "Y >= %s", s(y)),
        LayerMode::Below(y) => tr1("msg.layer.below", "Y <= %s", s(y)),
        LayerMode::Range(a, b) => tr2("msg.layer.range", "Y %s..%s", s(a.min(b)), s(a.max(b))),
    }
}

pub fn mirror_label(mirror: Mirror) -> Text {
    tr0(
        &format!("msg.mirror.{}", schem_core::plan::mirror_axis(mirror)),
        match mirror {
            Mirror::None => "none",
            Mirror::LeftRight => "flip Z (left/right)",
            Mirror::FrontBack => "flip X (front/back)",
        },
    )
}

pub fn hud_mode_label(mode: u32) -> Text {
    match mode {
        1 => tr0("settings.hud_mode.sidebar", "Sidebar (up to 15 lines)"),
        2 => tr0("settings.hud_mode.actionbar", "Action bar"),
        3 => tr0("settings.hud_mode.both", "Sidebar + action bar"),
        _ => tr0("settings.hud_mode.off", "Off"),
    }
}

pub fn sort_label(sort: MaterialSort) -> Text {
    match sort {
        MaterialSort::ToGather => tr0("settings.material_sort.to_gather", "Most left to gather"),
        MaterialSort::Total => tr0("settings.material_sort.total", "Largest total"),
        MaterialSort::Name => tr0("settings.material_sort.name", "Item ID (A-Z)"),
    }
}

/// Compact scope tag for phone sidebars (`All`, `Y=-60`, `-60..-56`, `>=-60`, `<=-60`).
pub fn short_layer_label(mode: LayerMode) -> Text {
    match mode {
        LayerMode::All => tr0("msg.scope_short.all", "All"),
        LayerMode::Single(y) => tr1("msg.scope_short.single", "Y=%s", s(y)),
        LayerMode::Above(y) => tr1("msg.scope_short.above", ">=%s", s(y)),
        LayerMode::Below(y) => tr1("msg.scope_short.below", "<=%s", s(y)),
        LayerMode::Range(a, b) => tr2("msg.scope_short.range", "%s..%s", s(a.min(b)), s(a.max(b))),
    }
}

pub fn tint_mode_label(mode: crate::holo_core::TintMode) -> Text {
    use crate::holo_core::TintMode;
    match mode {
        TintMode::Models => tr0("settings.holo_tint.models", "Models only"),
        TintMode::Balanced => tr0("settings.holo_tint.balanced", "Balanced"),
        TintMode::Full => tr0("settings.holo_tint.full", "Full verifier"),
    }
}

pub fn frame_mode_label(mode: crate::holo_core::FrameMode) -> Text {
    use crate::holo_core::FrameMode;
    match mode {
        FrameMode::Off => tr0("settings.holo_frame.off", "Off"),
        FrameMode::Layer => tr0("settings.holo_frame.layer", "Layer ring"),
        FrameMode::Box => tr0("settings.holo_frame.box", "Full box"),
    }
}

/// Full chat / panel explanation for an auto-placer pause.
pub fn auto_pause_label(pause: crate::auto_core::PlacePause, item: Option<&str>) -> Text {
    use crate::auto_core::PlacePause;
    let name = item.unwrap_or("?");
    match pause {
        PlacePause::DisabledByPolicy => tr0("msg.auto_pause.policy", "disabled by mod settings"),
        PlacePause::OtherDimension => tr0("msg.auto_pause.dim", "wrong dimension"),
        PlacePause::NotAlive => tr0("msg.auto_pause.dead", "waiting for respawn"),
        PlacePause::Spectator => tr0("msg.auto_pause.spectator", "unavailable in Spectator mode"),
        PlacePause::MayNotBuild => tr0("msg.auto_pause.build", "game mode / permissions forbid building"),
        PlacePause::OutOfReach => tr0("msg.auto_pause.reach", "too far - walk closer"),
        PlacePause::LayerDone => tr0("msg.auto_pause.done", "nearby layer(s) done - pick the next layer"),
        PlacePause::NoCandidate => tr0("msg.auto_pause.none", "nothing placeable in reach"),
        PlacePause::MissingItem => tr1("msg.auto_pause.item", "need %s in your inventory", s(name)),
        PlacePause::OnlySpecialItems => tr1(
            "msg.auto_pause.special",
            "%s: only renamed / NBT stacks carried - bring plain items",
            s(name),
        ),
        PlacePause::Obstructed => tr0("msg.auto_pause.blocked", "an entity is in the way"),
        PlacePause::CannotSurvive => tr0("msg.auto_pause.support", "needs a supporting block or open space"),
        PlacePause::NoSupportFace => tr0(
            "msg.auto_pause.face",
            "floating ghost: no neighbor block face in reach",
        ),
        PlacePause::UnsupportedBlock => tr0(
            "msg.auto_pause.unsupported",
            "place manually (water, chest, sign or special part)",
        ),
        PlacePause::WorldBorder => tr0("msg.auto_pause.border", "outside world border"),
        PlacePause::Protected => tr0("msg.auto_pause.protected", "spawn protection / region refused"),
        PlacePause::Vetoed => tr0("msg.auto_pause.veto", "placement vetoed (rolled back, no items lost)"),
        PlacePause::Unloaded => tr0("msg.auto_pause.chunk", "chunk not loaded"),
        PlacePause::Busy => tr0("msg.auto_pause.busy", "retrying safely (transaction busy / break cooldown)"),
        PlacePause::WrongOff => tr0(
            "msg.auto_pause.wrong_off",
            "wrong block in the way - turn on Replace wrong",
        ),
        PlacePause::NeedsTool => tr0(
            "msg.auto_pause.needs_tool",
            "put a matching tool in your hotbar to keep drops",
        ),
        PlacePause::UnsafeBreak => tr0(
            "msg.auto_pause.unsafe_break",
            "won't break this block (protected, container or unbreakable)",
        ),
        PlacePause::WrongPresent => tr0(
            "msg.auto_pause.wrong_present",
            "wrong block here - break it or use /schem auto on",
        ),
    }
}

/// Short phone-HUD tag for an auto-placer pause.
pub fn auto_pause_short(pause: crate::auto_core::PlacePause, item: Option<&str>) -> Text {
    use crate::auto_core::PlacePause;
    match pause {
        PlacePause::MissingItem | PlacePause::OnlySpecialItems => tr1(
            "msg.auto_short.item",
            "Need %s",
            s(truncate_chars(item.unwrap_or("?"), 12)),
        ),
        PlacePause::OutOfReach => tr0("msg.auto_short.reach", "Move closer"),
        PlacePause::LayerDone => tr0("msg.auto_short.done", "Layer done"),
        PlacePause::NoCandidate => tr0("msg.auto_short.none", "None in reach"),
        PlacePause::Obstructed => tr0("msg.auto_short.blocked", "In the way"),
        PlacePause::CannotSurvive => tr0("msg.auto_short.support", "Needs support"),
        PlacePause::NoSupportFace => tr0("msg.auto_short.no_neighbor", "No neighbor"),
        PlacePause::Protected | PlacePause::Vetoed | PlacePause::WorldBorder => {
            tr0("msg.auto_short.protected", "Protected")
        }
        PlacePause::UnsupportedBlock => tr0("msg.auto_short.unsupported", "Manual"),
        PlacePause::Unloaded => tr0("msg.auto_short.chunk", "Unloaded"),
        PlacePause::NotAlive => tr0("msg.auto_short.dead", "Respawn"),
        PlacePause::DisabledByPolicy | PlacePause::OtherDimension | PlacePause::Spectator | PlacePause::MayNotBuild => {
            tr0("msg.auto_short.mode", "Mode/dim")
        }
        PlacePause::Busy => tr0("msg.auto_short.busy", "Retrying"),
        PlacePause::WrongOff => tr0("msg.auto_short.wrong_off", "Wrong block"),
        PlacePause::NeedsTool => tr0("msg.auto_short.needs_tool", "Need tool"),
        PlacePause::UnsafeBreak => tr0("msg.auto_short.unsafe_break", "Can't break"),
        PlacePause::WrongPresent => tr0("msg.auto_short.wrong_present", "Wrong block"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn truncate_chars_never_splits_multibyte_arabic() {
        let arabic = "حجر مصقول";
        for max in 0..=12 {
            let out = truncate_chars(arabic, max);
            assert!(std::str::from_utf8(out.as_bytes()).is_ok());
            assert!(out.chars().count() <= max);
        }
        assert_eq!(truncate_chars("abc", 5), "abc");
        assert_eq!(truncate_chars("abcde", 4), "abc…");
        assert_eq!(truncate_chars("abcde", 1), "…");
    }

    #[test]
    fn layer_and_mirror_labels_match_transform_semantics() {
        // Mirror::LeftRight flips Z in schem-core / vanilla; FrontBack flips X.
        assert_eq!(schem_core::plan::mirror_axis(Mirror::LeftRight), "flip-z");
        assert_eq!(schem_core::plan::mirror_axis(Mirror::FrontBack), "flip-x");
        let _ = layer_label(LayerMode::Range(9, 3));
        let _ = short_layer_label(LayerMode::Range(9, 3));
        let _ = mirror_label(Mirror::LeftRight);
        let _ = hud_mode_label(3);
        let _ = sort_label(MaterialSort::ToGather);
        let _ = tint_mode_label(crate::holo_core::TintMode::Balanced);
        let _ = frame_mode_label(crate::holo_core::FrameMode::Layer);
        for pause in [
            crate::auto_core::PlacePause::MissingItem,
            crate::auto_core::PlacePause::OutOfReach,
            crate::auto_core::PlacePause::Vetoed,
            crate::auto_core::PlacePause::UnsupportedBlock,
        ] {
            let _ = auto_pause_label(pause, Some("Stone"));
            let _ = auto_pause_short(pause, Some("Stone"));
        }
    }
}

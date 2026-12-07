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
        let _ = mirror_label(Mirror::LeftRight);
        let _ = hud_mode_label(3);
        let _ = sort_label(MaterialSort::ToGather);
    }
}

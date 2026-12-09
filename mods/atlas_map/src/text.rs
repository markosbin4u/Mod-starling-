//! Text helpers: every player-facing line is localized, with an English fallback so a missing
//! translation key never shows a raw key on screen.

use mod_api::Text;
use mod_api::text::TextClick;

pub const GOLD: &str = "gold";
pub const GREEN: &str = "green";
pub const RED: &str = "red";

/// Plain literal from any displayable scalar.
pub fn s(value: impl std::fmt::Display) -> Text {
    Text::literal(value.to_string())
}

/// Translate `atlas_map.<key>` with `fallback` for a client that has no language entry.
pub fn tr(key: &str, fallback: &str, args: Vec<Text>) -> Text {
    Text::translate_with_fallback(format!("atlas_map.{key}"), fallback, args)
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

pub fn colored(mut text: Text, color: &str) -> Text {
    text.style.color = Some(color.to_string());
    text
}

/// A tappable chat button that runs `command` (built by this mod, never from user text).
pub fn run_button(mut label: Text, command: String, color: &str) -> Text {
    label.style.color = Some(color.to_string());
    label.style.bold = Some(true);
    label.style.click = Some(TextClick::RunCommand(command));
    label
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn translation_keys_use_the_mod_namespace() {
        let text = tr0("settings.enabled", "Enabled");
        let debug = format!("{text:?}");
        assert!(debug.contains("atlas_map.settings.enabled"), "{debug}");
    }
}

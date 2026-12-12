//! Customizable Controls key mappings plus the `/schemkeys` rebind/reset helper.
//!
//! Client key presses never forge gameplay packets and never send free-form command strings:
//! each registered Controls mapping emits one closed [`ControlAction`] over an `.optional()`
//! typed channel, and the server runs it through `commands::run_control` under the same per-player
//! rate limit and permission-0 checks as `/schem` buttons. Touch players keep every chat button;
//! keyboard, mouse, controller and control-socket users can rebind every action in
//! `Options > Controls > Litematica` (persisted by Starling in `sunrise-mods.txt`)
//! or with `/schemkeys bind <action> <key> [modifiers]`.

use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use mod_api::{
    ClientHost, ClientModifiers, ClientSetupContext, Command, KeyConflictContext, KeyRegistration,
    ModKeyMappingRef, PayloadId, RegisterClientCommandsEvent, Registrar, Text, ToServer,
};

use crate::text::{
    AQUA, GOLD, GRAY, GREEN, RED, YELLOW, colored, heading, row, run_button, s, tr0, tr1, tr2,
    tr3,
};
use crate::{MOD_ID, Shared};

pub const CONTROL_CHANNEL: &str = "schem_planner:control";
pub const CONTROL_WIRE_VERSION: &str = "2";
pub const KEY_CATEGORY: &str = "schem_planner.keys.category";

/// Closed set of quick actions accepted from client Controls bindings (no arbitrary arguments).
#[derive(Clone, Copy, Debug, PartialEq, Eq, mod_api::Wire)]
pub enum ControlAction {
    OpenPanel,
    ToggleHolo,
    CycleTint,
    CycleFrame,
    ToggleAuto,
    PlaceOnce,
    LayerPrev,
    LayerNext,
    LayerAtFeet,
    OriginAtFeet,
    OriginGround,
    Rotate90,
    ToggleCompactHud,
    ToggleEasyPlace,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeySpec {
    pub id: &'static str,
    pub default_key: &'static str,
    pub label: &'static str,
    pub action: ControlAction,
}

pub const KEY_SPECS: [KeySpec; 14] = [
    KeySpec { id: "open_panel", default_key: "key.keyboard.m", label: "schem_planner.keys.open_panel", action: ControlAction::OpenPanel },
    KeySpec { id: "toggle_holo", default_key: "key.keyboard.h", label: "schem_planner.keys.toggle_holo", action: ControlAction::ToggleHolo },
    KeySpec { id: "cycle_tint", default_key: "key.keyboard.unknown", label: "schem_planner.keys.cycle_tint", action: ControlAction::CycleTint },
    KeySpec { id: "cycle_frame", default_key: "key.keyboard.unknown", label: "schem_planner.keys.cycle_frame", action: ControlAction::CycleFrame },
    // `J`, not `N`: `N` opens the materials list, and a key cannot run two actions.
    KeySpec { id: "toggle_auto", default_key: "key.keyboard.j", label: "schem_planner.keys.toggle_auto", action: ControlAction::ToggleAuto },
    KeySpec { id: "place_once", default_key: "key.keyboard.v", label: "schem_planner.keys.place_once", action: ControlAction::PlaceOnce },
    KeySpec { id: "layer_prev", default_key: "key.keyboard.page.down", label: "schem_planner.keys.layer_prev", action: ControlAction::LayerPrev },
    KeySpec { id: "layer_next", default_key: "key.keyboard.page.up", label: "schem_planner.keys.layer_next", action: ControlAction::LayerNext },
    KeySpec { id: "layer_at_feet", default_key: "key.keyboard.unknown", label: "schem_planner.keys.layer_at_feet", action: ControlAction::LayerAtFeet },
    KeySpec { id: "origin_at_feet", default_key: "key.keyboard.unknown", label: "schem_planner.keys.origin_at_feet", action: ControlAction::OriginAtFeet },
    KeySpec { id: "origin_ground", default_key: "key.keyboard.unknown", label: "schem_planner.keys.origin_ground", action: ControlAction::OriginGround },
    KeySpec { id: "rotate_90", default_key: "key.keyboard.unknown", label: "schem_planner.keys.rotate_90", action: ControlAction::Rotate90 },
    KeySpec { id: "toggle_compact_hud", default_key: "key.keyboard.unknown", label: "schem_planner.keys.toggle_compact_hud", action: ControlAction::ToggleCompactHud },
    // Appended last so existing `/schemkeys bind <1..=13>` row numbers keep their meaning.
    KeySpec { id: "toggle_easy", default_key: "key.keyboard.unknown", label: "schem_planner.keys.toggle_easy", action: ControlAction::ToggleEasyPlace },
];

pub fn payload_id() -> PayloadId {
    PayloadId(CONTROL_CHANNEL.into())
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Look up a binding by its id, common alias, or 1-based row number shown by `/schemkeys`.
pub fn spec_index(raw: &str) -> Option<usize> {
    let norm = raw.trim().to_ascii_lowercase().replace('-', "_");
    if let Ok(n) = norm.parse::<usize>()
        && (1..=KEY_SPECS.len()).contains(&n)
    {
        return Some(n - 1);
    }
    let alias = match norm.as_str() {
        "panel" | "menu" | "open" => "open_panel",
        "holo" | "hologram" | "ghost" | "ghosts" => "toggle_holo",
        "tint" | "color" | "colour" => "cycle_tint",
        "frame" | "box" | "guide" => "cycle_frame",
        "auto" | "autoplace" | "auto_place" => "toggle_auto",
        "easy" | "easy_place" | "easyplace" => "toggle_easy",
        "place" | "once" | "place_one" => "place_once",
        "prev" | "previous" | "layer_down" => "layer_prev",
        "next" | "layer_up" => "layer_next",
        "here" | "layer_here" | "my_layer" => "layer_at_feet",
        "origin" | "origin_here" | "at_feet" => "origin_at_feet",
        "ground" | "on_ground" => "origin_ground",
        "rotate" | "rot" => "rotate_90",
        "hud" | "compact" | "compact_hud" => "toggle_compact_hud",
        other => other,
    };
    KEY_SPECS.iter().position(|spec| spec.id == alias)
}

/// Accept friendly names (`m`, `pageup`, `none`, `mouse:left`) as well as vanilla
/// `key.keyboard.*` / `key.mouse.*` identifiers; Starling performs the final registry check.
pub fn normalize_key(raw: &str) -> Result<String, ()> {
    let k = raw.trim().to_ascii_lowercase();
    if k.is_empty() || k.len() > 64 {
        return Err(());
    }
    match k.as_str() {
        "none" | "off" | "unbound" | "clear" | "unknown" => return Ok("key.keyboard.unknown".into()),
        "esc" => return Ok("key.keyboard.escape".into()),
        "pgup" | "pageup" => return Ok("key.keyboard.page.up".into()),
        "pgdn" | "pagedown" => return Ok("key.keyboard.page.down".into()),
        _ => {}
    }
    if k.len() == 1 && k.as_bytes()[0].is_ascii_alphanumeric() {
        return Ok(format!("key.keyboard.{k}"));
    }
    if let Some(button) = k.strip_prefix("mouse:")
        && matches!(button, "left" | "right" | "middle")
    {
        return Ok(format!("key.mouse.{button}"));
    }
    let tail = k
        .strip_prefix("key.keyboard.")
        .or_else(|| k.strip_prefix("key.mouse."))
        .unwrap_or(k.as_str());
    let named = matches!(
        tail,
        "space"
            | "enter"
            | "tab"
            | "backspace"
            | "escape"
            | "insert"
            | "delete"
            | "home"
            | "end"
            | "page.up"
            | "page.down"
            | "left"
            | "right"
            | "up"
            | "down"
            | "comma"
            | "period"
            | "slash"
            | "backslash"
            | "semicolon"
            | "apostrophe"
            | "minus"
            | "equal"
            | "grave.accent"
            | "left.bracket"
            | "right.bracket"
            | "left.shift"
            | "right.shift"
            | "left.control"
            | "right.control"
            | "left.alt"
            | "right.alt"
            | "caps.lock"
            | "num.lock"
            | "scroll.lock"
            | "print.screen"
            | "pause"
    );
    let function_key = tail
        .strip_prefix('f')
        .and_then(|n| n.parse::<u32>().ok())
        .is_some_and(|n| (1..=25).contains(&n));
    let mouse_num = k
        .starts_with("key.mouse.")
        && tail.parse::<u32>().is_ok_and(|n| (4..=8).contains(&n));
    if (named || function_key || mouse_num)
        && tail.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.')
    {
        if k.starts_with("key.mouse.") || k.starts_with("key.keyboard.") {
            return Ok(k);
        }
        return Ok(format!("key.keyboard.{tail}"));
    }
    if (k.starts_with("key.keyboard.") || k.starts_with("key.mouse."))
        && !tail.is_empty()
        && tail.len() <= 40
        && tail
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_'))
    {
        // Custom / keypad names are validated by `mod_key_mapping_set_binding` (`UnknownKey`).
        return Ok(k);
    }
    Err(())
}

/// Parse `shift`, `ctrl+alt`, `control-shift`, or GLFW bits `0..=7` (super is never bound).
pub fn parse_modifiers(raw: Option<&str>) -> Result<ClientModifiers, ()> {
    let Some(text) = raw.map(str::trim).filter(|t| !t.is_empty()) else {
        return Ok(ClientModifiers::default());
    };
    let norm = text.to_ascii_lowercase().replace('-', "+");
    if matches!(norm.as_str(), "none" | "no" | "off" | "0") {
        return Ok(ClientModifiers::default());
    }
    if let Ok(bits) = norm.parse::<u32>() {
        return if bits <= 7 {
            Ok(ClientModifiers::new(bits))
        } else {
            Err(())
        };
    }
    let mut bits = 0u32;
    for part in norm.split('+') {
        bits |= match part.trim() {
            "shift" | "s" => 1,
            "ctrl" | "control" | "c" => 2,
            "alt" | "a" => 4,
            _ => return Err(()),
        };
    }
    Ok(ClientModifiers::new(bits))
}

#[derive(Default)]
struct ClientKeys {
    handles: [Option<ModKeyMappingRef>; KEY_SPECS.len()],
    tick: u64,
    last_send_tick: Option<u64>,
    backoff_until: u64,
}

/// Owns the client Controls handles and the typed client -> server quick-action token.
#[derive(Default)]
pub struct ControlsHub {
    token: OnceLock<ToServer<ControlAction>>,
    keys: Arc<Mutex<ClientKeys>>,
}

impl ControlsHub {
    pub fn register(&self, r: &mut dyn Registrar, shared: &Arc<Shared>) {
        for spec in &KEY_SPECS {
            r.register_key_mapping(
                KeyRegistration::new(spec.id, spec.default_key)
                    .label(spec.label)
                    .category(KEY_CATEGORY)
                    .context(KeyConflictContext::InGame),
            );
        }
        let mut handlers = r.payload_handlers();
        let mut payloads = handlers.registrar(CONTROL_WIRE_VERSION).optional();
        let server = Arc::clone(shared);
        let token = payloads.play_to_server_typed::<ControlAction>(
            payload_id(),
            move |action, cx| {
                let Ok(player) = cx.player() else {
                    return Ok(());
                };
                let Ok(host) = cx.server_host() else {
                    return Ok(());
                };
                crate::commands::run_control(&server, host, player, action);
                Ok(())
            },
        );
        let _ = self.token.set(token);
    }

    pub fn client_setup(&self, host: &mut dyn ClientSetupContext) {
        let mut st = lock(&self.keys);
        for (slot, spec) in st.handles.iter_mut().zip(KEY_SPECS.iter()) {
            *slot = host.mod_key_mapping(MOD_ID, spec.id).ok();
        }
    }

    pub fn level_unload(&self) {
        let mut st = lock(&self.keys);
        st.backoff_until = st.tick.wrapping_add(40);
    }

    pub fn tick(&self, host: &mut dyn ClientHost) {
        if !host.on(MOD_ID) {
            return;
        }
        let Some(token) = self.token.get() else {
            return;
        };
        let mut st = lock(&self.keys);
        st.tick = st.tick.wrapping_add(1);
        let now = st.tick;
        if now < st.backoff_until {
            return;
        }
        let resolve_missing = st.handles.iter().any(Option::is_none) && now.is_multiple_of(20);
        for (idx, spec) in KEY_SPECS.iter().enumerate() {
            if st.handles[idx].is_none() {
                if !resolve_missing && now > 1 {
                    continue;
                }
                st.handles[idx] = host.mod_key_mapping(MOD_ID, spec.id).ok();
            }
            let Some(handle) = st.handles[idx] else {
                continue;
            };
            let mut clicks = 0u8;
            for _ in 0..2 {
                match handle.consume_click(host) {
                    Ok(true) => clicks += 1,
                    Ok(false) => break,
                    Err(_) => {
                        st.handles[idx] = host.mod_key_mapping(MOD_ID, spec.id).ok();
                        break;
                    }
                }
            }
            let ready = st
                .last_send_tick
                .is_none_or(|prev| now.saturating_sub(prev) >= 2);
            if clicks > 0 && ready {
                match token.send(host, &spec.action) {
                    Ok(_) => st.last_send_tick = Some(now),
                    // Vanilla-only server, disconnect or transient backpressure: back off calmly.
                    Err(_) => st.backoff_until = now.saturating_add(100),
                }
                break;
            }
        }
    }

    pub fn register_client_commands(&self, ev: &mut RegisterClientCommandsEvent<'_>) {
        for (usage, mode) in [
            ("schemkeys", KeyCmd::List),
            ("schemkeys list", KeyCmd::List),
            ("schemkeys bind [action:word] [key:word]", KeyCmd::Bind),
            (
                "schemkeys bind [action:word] [key:word] [mods:word]",
                KeyCmd::Bind,
            ),
            ("schemkeys reset [action:word]", KeyCmd::Reset),
        ] {
            let keys = Arc::clone(&self.keys);
            ev.commands.push(Command::new(usage).executes_client(move |host, cmd| {
                run_keys_command(&keys, host, cmd, mode)
            }));
        }
    }
}

#[derive(Clone, Copy)]
enum KeyCmd {
    List,
    Bind,
    Reset,
}

fn word<'a>(cmd: &'a mod_api::CommandInvocation, name: &str) -> Option<&'a str> {
    match cmd.argument(name) {
        Some(mod_api::CommandArgumentValue::String(v)) => Some(v.as_str()),
        _ => None,
    }
}

fn spec_label(spec: &KeySpec) -> Text {
    match spec.id {
        "open_panel" => tr0("keys.open_panel", "Open planner panel"),
        "toggle_holo" => tr0("keys.toggle_holo", "Toggle hologram"),
        "cycle_tint" => tr0("keys.cycle_tint", "Cycle tint (Models / Balanced / Full)"),
        "cycle_frame" => tr0("keys.cycle_frame", "Cycle frame (Off / Layer / Box)"),
        "toggle_auto" => tr0("keys.toggle_auto", "Toggle Survival auto-place"),
        "place_once" => tr0("keys.place_once", "Place one block now"),
        "layer_prev" => tr0("keys.layer_prev", "Previous layer"),
        "layer_next" => tr0("keys.layer_next", "Next layer"),
        "layer_at_feet" => tr0("keys.layer_at_feet", "My layer at feet"),
        "origin_at_feet" => tr0("keys.origin_at_feet", "Align origin at feet"),
        "origin_ground" => tr0("keys.origin_ground", "Align bottom on ground"),
        "rotate_90" => tr0("keys.rotate_90", "Rotate 90 deg"),
        "toggle_compact_hud" => tr0("keys.toggle_compact_hud", "Toggle compact HUD"),
        _ => tr0("keys.toggle_easy", "Toggle Easy Place (click places needed block)"),
    }
}

fn short_binding(key: &str, mods: ClientModifiers) -> String {
    if key == "key.keyboard.unknown" {
        return "Unbound".into();
    }
    let base = key
        .strip_prefix("key.keyboard.")
        .map(|t| format!("Key {t}"))
        .or_else(|| key.strip_prefix("key.mouse.").map(|t| format!("Mouse {t}")))
        .unwrap_or_else(|| key.to_string());
    let mut out = String::new();
    if mods.control() {
        out.push_str("Ctrl+");
    }
    if mods.alt() {
        out.push_str("Alt+");
    }
    if mods.shift() {
        out.push_str("Shift+");
    }
    out.push_str(&base);
    out
}

fn run_keys_command(
    keys: &Arc<Mutex<ClientKeys>>,
    host: &mut dyn ClientHost,
    cmd: &mod_api::CommandInvocation,
    mode: KeyCmd,
) -> Option<i32> {
    let handles = lock(keys).handles;
    match mode {
        KeyCmd::List => {
            let mut lines = vec![
                heading(tr0("msg.keys_header", "Litematica - quick keys")),
                colored(
                    tr0(
                        "msg.keys_hint",
                        "Rebind in Options > Controls > Litematica (saved in sunrise-mods.txt), or /schemkeys bind <action> <key> [shift|ctrl|alt+...]; 'none' unbinds.",
                    ),
                    GRAY,
                ),
                tr1(
                    "msg.keys_category_line",
                    "Controls category: %s (every action also works via /schem and chat buttons).",
                    tr0("keys.category", "Litematica"),
                ),
            ];
            for (i, spec) in KEY_SPECS.iter().enumerate() {
                let bound = handles[i]
                    .and_then(|h| {
                        // `binding` borrows from `host`; format into an owned `String` immediately.
                        h.binding(host)
                            .ok()
                            .map(|(k, m)| short_binding(k, m))
                    })
                    .unwrap_or_else(|| "?".into());
                lines.push(row(vec![
                    tr3(
                        "msg.keys_row",
                        "%s. %s: %s ",
                        s(i + 1),
                        spec_label(spec),
                        s(bound),
                    ),
                    run_button(
                        tr0("msg.keys_reset_btn", "[Reset]"),
                        format!("/schemkeys reset {}", spec.id),
                        YELLOW,
                    ),
                ]));
            }
            lines.push(row(vec![
                run_button(tr0("msg.keys_reset_all", "[Reset all]"), "/schemkeys reset all".into(), GOLD),
                run_button(tr0("msg.keys_open_panel", "[Planner panel]"), "/schem".into(), AQUA),
            ]));
            let n = lines.len() as i32;
            for line in lines {
                let _ = host.chat_line(line);
            }
            Some(n)
        }
        KeyCmd::Bind => {
            let action = word(cmd, "action").unwrap_or("");
            let raw_key = word(cmd, "key").unwrap_or("");
            let raw_mods = word(cmd, "mods");
            let Some(idx) = spec_index(action) else {
                let _ = host.chat_line(colored(
                    tr1("msg.keys_bad_action", "Unknown action '%s' (see /schemkeys list).", s(action)),
                    RED,
                ));
                return Some(0);
            };
            let (Ok(key), Ok(mods)) = (normalize_key(raw_key), parse_modifiers(raw_mods)) else {
                let _ = host.chat_line(colored(
                    tr2(
                        "msg.keys_bad_syntax",
                        "Could not read key '%s' / modifiers '%s' (example: /schemkeys bind toggle_auto b ctrl).",
                        s(raw_key),
                        s(raw_mods.unwrap_or("none")),
                    ),
                    RED,
                ));
                return Some(0);
            };
            let Some(handle) = handles[idx] else {
                let _ = host.chat_line(colored(
                    tr0("msg.keys_unavailable", "Controls mappings are not ready on this client yet."),
                    RED,
                ));
                return Some(0);
            };
            match handle.set_binding(host, &key, mods) {
                Ok(()) => {
                    let _ = host.chat_line(colored(
                        tr2(
                            "msg.keys_bound",
                            "%s -> %s (saved to sunrise-mods.txt).",
                            spec_label(&KEY_SPECS[idx]),
                            s(short_binding(&key, mods)),
                        ),
                        GREEN,
                    ));
                    Some(1)
                }
                Err(err) => {
                    let _ = host.chat_line(colored(
                        tr2(
                            "msg.keys_refused",
                            "Could not bind '%s': %s",
                            s(&key),
                            s(format!("{err:?}")),
                        ),
                        RED,
                    ));
                    Some(0)
                }
            }
        }
        KeyCmd::Reset => {
            let action = word(cmd, "action").unwrap_or("");
            if action.eq_ignore_ascii_case("all") {
                let mut done = 0i32;
                for handle in handles.into_iter().flatten() {
                    if handle.reset_binding(host).is_ok() {
                        done += 1;
                    }
                }
                let _ = host.chat_line(colored(
                    tr1("msg.keys_reset_count", "Reset %s quick keys to defaults.", s(done)),
                    GREEN,
                ));
                return Some(done);
            }
            let Some(idx) = spec_index(action) else {
                let _ = host.chat_line(colored(
                    tr1("msg.keys_bad_action", "Unknown action '%s' (see /schemkeys list).", s(action)),
                    RED,
                ));
                return Some(0);
            };
            let Some(handle) = handles[idx] else {
                let _ = host.chat_line(colored(
                    tr0("msg.keys_unavailable", "Controls mappings are not ready on this client yet."),
                    RED,
                ));
                return Some(0);
            };
            match handle.reset_binding(host) {
                Ok(()) => {
                    let _ = host.chat_line(colored(
                        tr1("msg.keys_reset_one", "Reset %s to its default key.", spec_label(&KEY_SPECS[idx])),
                        GREEN,
                    ));
                    Some(1)
                }
                Err(err) => {
                    let _ = host.chat_line(colored(
                        tr1("msg.keys_reset_err", "Reset refused: %s", s(format!("{err:?}"))),
                        RED,
                    ));
                    Some(0)
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn action_lookup_accepts_ids_aliases_and_row_numbers() {
        assert_eq!(spec_index("open_panel"), Some(0));
        assert_eq!(spec_index("menu"), Some(0));
        assert_eq!(spec_index("auto-place"), Some(4));
        assert_eq!(spec_index("place"), Some(5));
        assert_eq!(spec_index("1"), Some(0));
        assert_eq!(spec_index("13"), Some(12));
        assert_eq!(spec_index("easy_place"), Some(13));
        assert_eq!(spec_index("easy"), Some(13));
        assert_eq!(spec_index("14"), Some(13));
        assert_eq!(spec_index("0"), None);
        assert_eq!(spec_index("15"), None);
        assert_eq!(spec_index("setblock"), None);
        assert!(KEY_SPECS.windows(2).all(|w| w[0].id != w[1].id));
    }

    #[test]
    fn key_normalizer_handles_friendly_and_vanilla_names_safely() {
        assert_eq!(normalize_key("M").as_deref(), Ok("key.keyboard.m"));
        assert_eq!(normalize_key("7").as_deref(), Ok("key.keyboard.7"));
        assert_eq!(normalize_key("none").as_deref(), Ok("key.keyboard.unknown"));
        assert_eq!(normalize_key("pgup").as_deref(), Ok("key.keyboard.page.up"));
        assert_eq!(normalize_key("F5").as_deref(), Ok("key.keyboard.f5"));
        assert_eq!(normalize_key("mouse:left").as_deref(), Ok("key.mouse.left"));
        assert_eq!(normalize_key("key.mouse.4").as_deref(), Ok("key.mouse.4"));
        assert_eq!(
            normalize_key("key.keyboard.keypad.1").as_deref(),
            Ok("key.keyboard.keypad.1")
        );
        assert!(normalize_key("").is_err());
        assert!(normalize_key("hello world").is_err());
        assert!(normalize_key("/give").is_err());
        assert!(normalize_key("key.keyboard.bad;name").is_err());
    }

    #[test]
    fn modifier_parser_matches_glfw_bits_without_super() {
        assert_eq!(parse_modifiers(None).unwrap().bits, 0);
        assert_eq!(parse_modifiers(Some("none")).unwrap().bits, 0);
        assert_eq!(parse_modifiers(Some("shift")).unwrap().bits, 1);
        assert_eq!(parse_modifiers(Some("Ctrl+Alt")).unwrap().bits, 6);
        assert_eq!(parse_modifiers(Some("control-shift")).unwrap().bits, 3);
        assert_eq!(parse_modifiers(Some("7")).unwrap().bits, 7);
        assert!(parse_modifiers(Some("8")).is_err());
        assert!(parse_modifiers(Some("super")).is_err());
        assert!(parse_modifiers(Some("ctrl+")).is_err());
    }
}

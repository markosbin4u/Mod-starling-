//! `/schem` command tree: permission-0, personal per player, touch-first clickable output.
//! Also backs `run_control` (typed keybind actions) so every binding has exact command + chat-button
//! parity. World writes happen only through the opt-in `/schem auto` / `/schem place once` path in
//! `auto_place` (real pristine items, reach/permission/survival checks, one transaction per block).

use std::fs;
use std::sync::Arc;

use mod_api::{
    Command, CommandArgumentValue, CommandInvocation, Host, HostBlockStates, PlayerRef,
    RegisterCommandsEvent, ServerHost, Text,
};
use schem_core::formats::{self, Format};
use schem_core::placement::{LayerMode, Placement};
use schem_core::plan::{
    self, DEFAULT_MAX_FILE_BYTES, DEFAULT_MAX_UNPACKED, GatherSummary, MaterialSort, PlanMeta,
    compact_stacks, export_stem, page_window, quote_arg,
};
use schem_core::transform::{Mirror, Rotation};

use crate::auto_core::{
    CONTROL_MIN_INTERVAL, ground_origin_y, pick_ground_y,
};
use crate::controls::ControlAction;
use crate::holo::{self, holo_mode_label, placed_style_label};
use crate::holo_core::{
    FrameMode, HoloMode, PlacedStyle, TintMode, fnv1a64, next_frame_mode, next_holo_mode,
    next_tint_mode, parse_frame_arg, parse_holo_mode_arg, parse_placed_arg, parse_tint_arg,
    parse_toggle_arg, step_override,
};
use crate::session::{
    self, Prefs, Session, Store, exports_dir, read_schematic_file, scan_layer, schematics_dir,
    short_dim, update_hud, verify_line,
};
use crate::text::{
    AQUA, GOLD, GRAY, GREEN, RED, WHITE, YELLOW, auto_pause_label, colored, copy_button,
    frame_mode_label, heading, hud_mode_label, layer_label, mirror_label, row, run_button, s,
    short_layer_label, sort_label, tint_mode_label, tr0, tr1, tr2, tr3, tr4, tr5, tr6, tr7, tr9,
    tr10, truncate_chars,
};
use crate::{MOD_ID, Shared};

/// How long the hologram look may wait before it is written.
///
/// Every edit remembers the look, but writing on each one would mean a disk write per drag on a
/// phone. Two seconds is short enough that killing the app loses nothing a player would notice,
/// and long enough that a slider drag costs one write.
const HOLO_SAVE_TICKS: u64 = 40;

type CmdResult = Result<i32, Box<Text>>;
type Handler = fn(&Arc<Shared>, &mut dyn ServerHost, &CommandInvocation) -> CmdResult;

const LIST_PAGE_SIZE: usize = 8;
const MATERIAL_PAGE_SIZE: usize = 6;
const LAYER_PAGE_SIZE: usize = 8;
const COMMAND_ALIAS: &str = "litematica";

/// Public-name mirror of every `/schem …` usage (`/litematica …`). Chat buttons keep emitting
/// `/schem …` so v0.3.3 and v0.3.4 peers accept the same clicks; id and wire channels stay `schem_planner`.
fn alias_usage(usage: &str) -> Option<String> {
    let rest = usage.strip_prefix("schem")?;
    (rest.is_empty() || rest.starts_with(' ')).then(|| format!("{COMMAND_ALIAS}{rest}"))
}

fn bind(ev: &mut RegisterCommandsEvent<'_>, shared: &Arc<Shared>, usage: &str, f: Handler) {
    let shared = Arc::clone(shared);
    ev.commands.push(
        Command::new(usage).executes(move |host, _source, cmd| f(&shared, host, cmd)),
    );
}

pub fn register(shared: &Arc<Shared>, ev: &mut RegisterCommandsEvent<'_>) {
    for (usage, f) in [
        ("schem", dashboard as Handler),
        ("schem help", help),
        ("schem folder", folder),
        ("schem list", list),
        ("schem list [page:integer(1,10000)]", list),
        ("schem load [file:string]", load),
        ("schem load [file:string] [pos:block_pos]", load),
        ("schem unload", unload),
        ("schem info", info_cmd),
        ("schem materials", materials),
        ("schem materials [page:integer(1,10000)]", materials),
        ("schem materials all", materials),
        ("schem materials all [page:integer(1,10000)]", materials),
        ("schem sort", sort),
        ("schem layers", layers),
        ("schem layers [page:integer(1,10000)]", layers),
        ("schem origin", origin_panel),
        ("schem origin here", origin_here),
        ("schem origin ground", origin_ground),
        ("schem origin ground [dy:integer(-16,16)]", origin_ground),
        ("schem origin set [pos:block_pos]", origin_set),
        (
            "schem origin move [dx:integer(-1000000,1000000)] [dy:integer(-1000000,1000000)] [dz:integer(-1000000,1000000)]",
            origin_move,
        ),
        ("schem step [blocks:integer(1,64)]", step_size),
        ("schem rotate", rotate),
        ("schem rotate [deg:word]", rotate),
        ("schem mirror", mirror),
        ("schem mirror [axis:word]", mirror),
        ("schem layer", layer_panel),
        ("schem layer [mode:string]", layer_set),
        ("schem layer at [y:integer(-1000000,1000000)]", layer_at),
        ("schem layer step [delta:integer(-100,100)]", layer_step),
        (
            "schem layer range [min:integer(-1000000,1000000)] [max:integer(-1000000,1000000)]",
            layer_range,
        ),
        ("schem hud", hud),
        ("schem hud [mode:word]", hud),
        ("schem hud compact", hud_compact),
        ("schem hud compact [state:word]", hud_compact),
        ("schem hud items", hud_items),
        ("schem hud items [scope:word]", hud_items),
        ("schem holo", holo_panel),
        ("schem holo [mode:word]", holo_set),
        ("schem holo placed", holo_placed),
        ("schem holo placed [style:word]", holo_placed),
        ("schem holo tint", holo_tint),
        ("schem holo tint [mode:word]", holo_tint),
        ("schem holo frame", holo_frame),
        ("schem holo frame [mode:word]", holo_frame),
        ("schem holo box", holo_box),
        ("schem holo box [state:word]", holo_box),
        ("schem holo details", holo_details),
        ("schem holo alpha [pct:integer(0,95)]", holo_alpha),
        ("schem holo radius [blocks:integer(0,256)]", holo_radius),
        ("schem holo save", holo_save),
        ("schem holo reset", holo_reset),
        ("schem holo refresh", holo_refresh),
        ("schem auto", auto_cmd),
        ("schem auto [state:word]", auto_cmd),
        ("schem auto replace", auto_replace_cmd),
        ("schem auto replace [mode:word]", auto_replace_cmd),
        ("schem auto interval [ticks:integer(1,20)]", auto_interval_cmd),
        ("schem auto burst [blocks:integer(1,4)]", auto_burst_cmd),
        ("schem easy", easy_cmd),
        ("schem easy hold", easy_hold_cmd),
        ("schem easy hold [state:word]", easy_hold_cmd),
        ("schem easy [mode:word]", easy_cmd),
        ("schem place once", place_once),
        ("schem verify", verify),
        ("schem export", export),
        ("schem export [format:word]", export),
    ] {
        bind(ev, shared, usage, f);
        if let Some(alias) = alias_usage(usage) {
            bind(ev, shared, &alias, f);
        }
    }
}

fn arg_str<'a>(cmd: &'a CommandInvocation, name: &str) -> Option<&'a str> {
    match cmd.argument(name) {
        Some(CommandArgumentValue::String(v)) => Some(v.as_str()),
        _ => None,
    }
}

fn arg_int(cmd: &CommandInvocation, name: &str) -> Option<i32> {
    match cmd.argument(name) {
        Some(CommandArgumentValue::Integer(v)) => Some(*v),
        _ => None,
    }
}

fn arg_pos(cmd: &CommandInvocation, name: &str) -> Option<[i32; 3]> {
    match cmd.argument(name) {
        Some(CommandArgumentValue::BlockPos(p)) => Some(*p),
        _ => None,
    }
}

fn fail(text: Text) -> Box<Text> {
    Box::new(text)
}

fn send(host: &mut dyn ServerHost, player: Option<PlayerRef>, lines: Vec<Text>) {
    for line in lines {
        if let Some(p) = player {
            let _ = p.tell(host, line);
        } else {
            let _ = host.commands().feedback(line, false);
        }
    }
}

fn guard(shared: &Shared, host: &dyn Host) -> Result<Prefs, Box<Text>> {
    let prefs = shared.prefs(host);
    if !host.on(MOD_ID) || !prefs.enabled {
        return Err(fail(tr0(
            "msg.disabled",
            "Litematica is disabled (Options > Mods > Litematica).",
        )));
    }
    Ok(prefs)
}

fn player_guard(
    shared: &Shared,
    host: &dyn Host,
    cmd: &CommandInvocation,
) -> Result<(PlayerRef, Prefs), Box<Text>> {
    let prefs = guard(shared, host)?;
    let player = cmd
        .player()
        .ok_or_else(|| fail(tr0("msg.player_only", "Run this command in-game as a player.")))?;
    Ok((player, prefs))
}

fn player_block_pos(host: &dyn Host, player: PlayerRef) -> [i32; 3] {
    player
        .entity()
        .position(host)
        .map_or([0, 64, 0], |[x, y, z]| {
            [x.floor() as i32, y.floor() as i32, z.floor() as i32]
        })
}

fn player_dim(host: &dyn Host, player: PlayerRef) -> String {
    player.dimension(host)
        .map(|d| d.as_str().to_string())
        .unwrap_or_else(|| "minecraft:overworld".to_string())
}

fn schematic_size(schem: &schem_core::schematic::Schematic) -> [i32; 3] {
    let (lo, hi) = schem.bounds();
    schem_core::area::size(lo, hi).unwrap_or(schem.metadata.enclosing_size)
}

fn help_lines() -> Vec<Text> {
    vec![
        heading(tr0(
            "msg.help_header",
            "Litematica - quick start",
        )),
        colored(
            tr0(
                "msg.help_brand",
                "Unofficial Starling port inspired by Litematica (not affiliated with masa). Both /litematica and /schem work.",
            ),
            GRAY,
        ),
        tr0(
            "msg.help_import",
            "1. Put .litematic / .schem files in config/schematics ([Folder] shows your Android path).",
        ),
        tr0(
            "msg.help_load",
            "2. Tap [Files] > [Load] (or /schem load <file>), then [On ground] to align the build.",
        ),
        tr0(
            "msg.help_place",
            "3. Easy Place starts ON: aim at a ghost and tap/hold Place ([Easy] / [Hold] changes it).",
        ),
        tr0(
            "msg.help_layer",
            "4. Layers: [At feet] follows your Y; /schem layer next|prev|all|~+N; [Items: ...] switches layer/all.",
        ),
        tr0(
            "msg.help_materials",
            "5. Right HUD: Y progress, total Need (+ shulkers), then top items as have/total. [Materials] lists all.",
        ),
        tr0(
            "msg.help_holo",
            "6. Look: /schem has [Holo], [Tint], [Frame], [Placed]; [HUD] cycles sidebar / action bar / compact.",
        ),
        tr0(
            "msg.help_export",
            "7. Hands-free: [Auto] starts OFF; Replace mines red wrong blocks fairly. [Export] saves material lists.",
        ),
        colored(
            tr0(
                "msg.help_noncheat",
                "Fair play: real plain items in reach (empty hand OK), no created items, chests never broken. Water, chests & signs are placed by you.",
            ),
            GRAY,
        ),
        row(vec![
            run_button(s("[Files]"), "/schem list".into(), GREEN),
            run_button(s("[Folder]"), "/schem folder".into(), AQUA),
            run_button(tr0("msg.ctl_easy_open", "[Easy]"), "/schem easy".into(), GREEN),
            run_button(tr0("msg.ctl_materials", "[Materials]"), "/schem materials".into(), GOLD),
            run_button(tr0("msg.ctl_panel", "[Panel]"), "/schem".into(), WHITE),
        ]),
    ]
}

fn controls_lines(session: &Session, prefs: Prefs) -> Vec<Text> {
    unified_panel_lines(session, prefs)
}

/// Short post-load quick start (hint + one button row) instead of dumping the whole panel into
/// chat after every `[Load]`; `[Panel]` / `/schem` opens every control.
fn loaded_quick_lines(session: &Session, prefs: Prefs) -> Vec<Text> {
    let easy_on = session.effective_easy_place(prefs);
    let (easy_text, easy_color) = if !prefs.easy_place_allow {
        (tr0("msg.auto_state_blocked", "Off (policy)"), GRAY)
    } else {
        replace_state_text(easy_on)
    };
    vec![
        colored(
            tr1(
                "msg.loaded_hint",
                "Easy: %s - aim at a ghost & tap/hold Place. Align first:",
                colored(easy_text.clone(), easy_color),
            ),
            GRAY,
        ),
        row(vec![
            run_button(
                tr0("msg.ctl_on_ground", "[On ground]"),
                "/schem origin ground".into(),
                AQUA,
            ),
            run_button(
                tr0("msg.ctl_origin_feet", "[Build at feet]"),
                "/schem origin here".into(),
                AQUA,
            ),
            run_button(
                tr1("msg.ctl_easy", "[Easy: %s]", easy_text),
                "/schem easy toggle".into(),
                if !prefs.easy_place_allow {
                    GRAY
                } else if easy_on {
                    GREEN
                } else {
                    YELLOW
                },
            ),
            run_button(
                tr0("msg.ctl_materials", "[Materials]"),
                "/schem materials".into(),
                GOLD,
            ),
            run_button(tr0("msg.ctl_panel", "[Panel]"), "/schem".into(), WHITE),
        ]),
    ]
}

fn auto_state_text(session: &Session, prefs: Prefs) -> (Text, &'static str) {
    if !prefs.auto_place_allow {
        return (tr0("msg.auto_state_blocked", "Off (policy)"), GRAY);
    }
    if let Some(mine) = &session.auto.mining {
        return (
            tr1("sidebar.auto_mining", "Mine %s%%", s(mine.percent())),
            GOLD,
        );
    }
    if let Some(pause) = session.auto.pause {
        let item = session
            .auto
            .pause_item
            .as_deref()
            .map(|id| session.items.name_of(id));
        return (
            tr2(
                "msg.auto_state_paused",
                "%s: %s",
                if session.auto.enabled {
                    tr0("msg.state_on", "On")
                } else {
                    tr0("msg.state_off", "Off")
                },
                auto_pause_label(pause, item.as_deref()),
            ),
            if session.auto.enabled { YELLOW } else { GRAY },
        );
    }
    if session.auto.enabled {
        (tr0("msg.state_on", "On"), GREEN)
    } else {
        (tr0("msg.state_off", "Off"), GRAY)
    }
}

/// One-screen phone panel shared by `/schem` and `/schem holo`: unambiguous layer-vs-material
/// lines, then compact tappable rows for layers, feet/ground anchors, hologram and auto-place.
fn unified_panel_lines(session: &Session, prefs: Prefs) -> Vec<Text> {
    let p = &session.placement;
    let size = schematic_size(&p.schematic);
    let step = session.move_step;
    let mode = session.effective_holo_mode(prefs);
    let tint = session.effective_holo_tint(prefs);
    let frame = session.effective_holo_frame(prefs);
    let placed = session.effective_holo_placed(prefs);
    let tracked = session
        .last_tracked_y
        .or_else(|| session.progress.as_ref().map(|pr| pr.y));
    let mat_mode = session.hud_material_mode(tracked);
    let summary = session.summary_for(mat_mode, session.effective_sort(prefs));
    let all_summary = if mat_mode == LayerMode::All {
        None
    } else {
        Some(session.summary_for(LayerMode::All, session.effective_sort(prefs)))
    };
    let (auto_text, auto_color) = auto_state_text(session, prefs);
    let easy_on = session.effective_easy_place(prefs);
    let (easy_text, _) = replace_state_text(easy_on);
    let easy_hold = session.effective_easy_hold(prefs);
    let (hold_text, hold_color) = replace_state_text(easy_hold);
    let hud_layout = if session.effective_hud_compact(prefs) {
        tr0("msg.hud_layout_compact", "Compact")
    } else {
        tr0("msg.hud_layout_full", "Full")
    };
    let mut origin_row = vec![
        run_button(
            tr0("msg.ctl_origin_feet", "[Build at feet]"),
            "/schem origin here".into(),
            AQUA,
        ),
        run_button(
            tr0("msg.ctl_on_ground", "[On ground]"),
            "/schem origin ground".into(),
            AQUA,
        ),
    ];
    if !session.panel_compact {
        origin_row.push(run_button(
            s("[Ground -1]"),
            "/schem origin ground -1".into(),
            AQUA,
        ));
    }
    origin_row.extend([
        run_button(
            tr1("msg.ctl_move_step", "[Move ±%s]", s(step)),
            "/schem origin".into(),
            WHITE,
        ),
        run_button(tr0("msg.ctl_rotate", "[Rotate 90]"), "/schem rotate".into(), YELLOW),
        run_button(tr0("msg.ctl_mirror", "[Mirror]"), "/schem mirror".into(), YELLOW),
    ]);
    let mut file_row = vec![run_button(s("[Files]"), "/schem list".into(), GREEN)];
    if !session.panel_compact {
        file_row.push(run_button(
            tr0("msg.ctl_export", "[Export]"),
            "/schem export".into(),
            AQUA,
        ));
    }
    file_row.extend([
        run_button(
            if session.panel_compact {
                tr0("msg.ctl_details", "[Details]")
            } else {
                tr0("msg.ctl_less", "[Less]")
            },
            "/schem holo details".into(),
            WHITE,
        ),
        run_button(tr0("msg.ctl_unload", "[Unload]"), "/schem unload".into(), RED),
    ]);
    let mut layer_row = vec![
        run_button(tr0("msg.prev", "[< Prev]"), "/schem layer prev".into(), GREEN),
        run_button(tr0("msg.ctl_at_feet", "[At feet]"), "/schem layer here".into(), GREEN),
        run_button(tr0("msg.next", "[Next >]"), "/schem layer next".into(), GREEN),
    ];
    if session.layer_mode == LayerMode::All {
        layer_row.push(run_button(
            tr1(
                "msg.ctl_items_scope",
                "[Items: %s]",
                short_layer_label(mat_mode),
            ),
            "/schem hud items".into(),
            GOLD,
        ));
    } else {
        layer_row.push(run_button(tr0("msg.ctl_all", "[All]"), "/schem layer all".into(), GOLD));
    }
    layer_row.push(run_button(s("[Y]"), "/schem layer".into(), AQUA));

    let mut out = vec![
        heading(tr5(
            "msg.panel_title",
            "%s [%sx%sx%s] @ %s",
            s(truncate_chars(&p.file_name, 24)),
            s(size[0]),
            s(size[1]),
            s(size[2]),
            s(short_dim(&session.dimension)),
        )),
        match session.progress.as_ref().filter(|pr| pr.complete) {
            Some(pr) => tr5(
                "msg.panel_layer",
                "Layer: %s | Y=%s: %s/%s (%s%)",
                short_layer_label(session.layer_mode),
                s(pr.y),
                s(pr.placed),
                s(pr.total),
                s(session::progress_pct(pr)),
            ),
            None => tr1(
                "msg.panel_layer_only",
                "Layer: %s (see /schem verify)",
                short_layer_label(session.layer_mode),
            ),
        },
        if let Some(all) = &all_summary {
            tr6(
                "msg.panel_items_both",
                "Items %s: %s/%s (left %s) | All: %s units, %s shulk left",
                short_layer_label(mat_mode),
                s(summary.useful_carried_units),
                s(summary.total_units),
                s(summary.to_gather_units),
                s(all.to_gather_units),
                s(all.remaining_shulker_boxes),
            )
        } else {
            tr5(
                "msg.panel_items_all",
                "Items (ALL layers): carried %s / total %s | left %s | %s shulkers left (%s types)",
                s(summary.useful_carried_units),
                s(summary.total_units),
                s(summary.to_gather_units),
                s(summary.remaining_shulker_boxes),
                s(summary.rows.len()),
            )
        },
        row(layer_row),
        row(origin_row),
        row(vec![
            run_button(
                tr1("msg.ctl_holo_short", "[Holo: %s]", holo_mode_label(mode)),
                "/schem holo toggle".into(),
                if mode == HoloMode::Off { GRAY } else { AQUA },
            ),
            run_button(
                tr1("msg.ctl_tint", "[Tint: %s]", tint_mode_label(tint)),
                "/schem holo tint".into(),
                AQUA,
            ),
            run_button(
                tr1("msg.ctl_frame", "[Frame: %s]", frame_mode_label(frame)),
                "/schem holo frame".into(),
                if frame == FrameMode::Off { GRAY } else { AQUA },
            ),
            run_button(
                tr1("msg.ctl_placed_short", "[Placed: %s]", placed_style_label(placed)),
                "/schem holo placed".into(),
                if placed == PlacedStyle::Faint { GREEN } else { GRAY },
            ),
        ]),
        row(vec![
            run_button(
                tr1("msg.ctl_easy", "[Easy: %s]", easy_text),
                "/schem easy toggle".into(),
                if !prefs.easy_place_allow { GRAY } else if easy_on { GREEN } else { YELLOW },
            ),
            run_button(
                tr1("msg.ctl_easy_hold", "[Hold: %s]", hold_text),
                "/schem easy hold toggle".into(),
                if !prefs.easy_place_allow { GRAY } else { hold_color },
            ),
            run_button(
                tr1("msg.ctl_auto", "[Auto: %s]", auto_text),
                "/schem auto".into(),
                auto_color,
            ),
            run_button(tr0("msg.ctl_place_once", "[Place once]"), "/schem place once".into(), YELLOW),
        ]),
        row(vec![
            run_button(tr0("msg.ctl_materials", "[Materials]"), "/schem materials".into(), GOLD),
            run_button(tr0("msg.holo_btn_verify", "[Verify]"), "/schem verify".into(), GREEN),
            run_button(
                tr0("msg.ctl_hud", "[HUD]"),
                "/schem hud".into(),
                GOLD,
            ),
            run_button(
                tr1("msg.ctl_compact", "[HUD: %s]", hud_layout),
                "/schem hud compact".into(),
                GOLD,
            ),
        ]),
        row(file_row),
    ];
    if !session.panel_compact {
        // Only hologram sliders/diagnostics here: `info_lines` already appends `controls_lines`,
        // so calling `info_lines` back from here would both duplicate the summary and recurse.
        out.extend(holo_detail_lines(session, prefs));
    }
    out
}

fn holo_detail_lines(session: &Session, prefs: Prefs) -> Vec<Text> {
    let alpha = session.effective_holo_alpha(prefs);
    let radius = session.effective_holo_radius(prefs);
    let alpha_down = step_override(Some(alpha), prefs.holo_alpha, -10, 12, 90);
    let alpha_up = step_override(Some(alpha), prefs.holo_alpha, 10, 12, 90);
    let rad_down = step_override(Some(radius), prefs.holo_radius, -16, 16, 192);
    let rad_up = step_override(Some(radius), prefs.holo_radius, 16, 16, 192);
    vec![
        tr2(
            "msg.holo_layer",
            "Layer filter: %s | Face overlay: %s%% (Options > Mods > Litematica > Hologram)",
            layer_label(session.layer_mode),
            s(prefs.holo_overlay_alpha),
        ),
        row(vec![
            run_button(s(format!("[Alpha {alpha}% -10]")), format!("/schem holo alpha {alpha_down}"), AQUA),
            run_button(s("[Alpha +10]"), format!("/schem holo alpha {alpha_up}"), AQUA),
            run_button(s(format!("[Radius {radius} -16]")), format!("/schem holo radius {rad_down}"), AQUA),
            run_button(s("[Radius +16]"), format!("/schem holo radius {rad_up}"), AQUA),
            run_button(tr0("msg.holo_btn_reset", "[Defaults]"), "/schem holo reset".into(), WHITE),
            run_button(tr0("msg.ctl_holo_refresh", "[Redraw]"), "/schem holo refresh".into(), GOLD),
        ]),
        holo::legend_line(),
    ]
}

fn help(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    guard(shared, host)?;
    let player = cmd.player();
    send(host, player, help_lines());
    Ok(1)
}

/// The one unprompted message: how to start, with a button that opens the menu and one that
/// answers the only other question a new player has (where the files go).
fn send_welcome(host: &mut dyn ServerHost, player: PlayerRef) {
    let lines = vec![
        tr0(
            "msg.welcome",
            "Litematica is ready. Put a .litematic in config/schematics, then tap [Open menu] and Load - or type /schemlocal to list the files already on your phone.",
        ),
        row(vec![
            run_button(
                tr0("msg.welcome_btn", "[Open menu]"),
                "/schem".into(),
                GOLD,
            ),
            run_button(
                tr0("msg.welcome_folder", "[Where do files go?]"),
                "/schem folder".into(),
                AQUA,
            ),
        ]),
    ];
    send(host, Some(player), lines);
}

fn folder(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    guard(shared, host)?;
    let player = cmd.player();
    let dir = schematics_dir(host);
    let display = dir.display().to_string();
    let mut lines = vec![
        heading(tr0("msg.folder_header", "Schematics folder:")),
        row(vec![s(&display), copy_button(tr0("msg.copy_path", "[Copy path]"), &display)]),
        tr0(
            "msg.android_hint",
            "Android: system Files app > Starling Preview > config > schematics (or Android/data shared StarlingPreview/config/schematics with All-files access; isolated profiles use profiles/<profile>/config/schematics).",
        ),
    ];
    if let Err(e) = fs::create_dir_all(&dir) {
        lines.push(colored(
            tr1("msg.export_failed", "Export failed: %s", s(format!("create dir: {e}"))),
            RED,
        ));
    }
    send(host, player, lines);
    Ok(1)
}

fn pager(command_base: &str, page: usize, pages: usize) -> Text {
    let mut parts = Vec::new();
    if page > 1 {
        parts.push(run_button(
            tr0("msg.prev", "[< Prev]"),
            format!("{command_base} {}", page - 1),
            GREEN,
        ));
    }
    parts.push(colored(
        tr2("msg.page_of", "Page %s/%s", s(page), s(pages)),
        GRAY,
    ));
    if page < pages {
        parts.push(run_button(
            tr0("msg.next", "[Next >]"),
            format!("{command_base} {}", page + 1),
            GREEN,
        ));
    }
    row(parts)
}

fn list(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    guard(shared, host)?;
    let player = cmd.player();
    let dir = schematics_dir(host);
    let files = session::list_files(&dir);
    if files.is_empty() {
        send(
            host,
            player,
            vec![
                tr0(
                    "msg.list_empty",
                    "No schematics yet. Put .litematic, .schem, .schematic or .nbt files in config/schematics (see /schem folder).",
                ),
                run_button(s("[Folder]"), "/schem folder".into(), AQUA),
            ],
        );
        return Ok(0);
    }
    let asked = arg_int(cmd, "page").unwrap_or(1).max(1) as usize;
    let (page, pages, start, end) = page_window(files.len(), asked.saturating_sub(1), LIST_PAGE_SIZE);
    let mut lines = vec![heading(tr3(
        "msg.list_header",
        "Schematics in config/schematics (%s files) - page %s/%s",
        s(files.len()),
        s(page + 1),
        s(pages),
    ))];
    for entry in &files[start..end] {
        let kib = entry.size.div_ceil(1024);
        lines.push(row(vec![
            tr2("msg.list_row", "%s (%s KiB) ", s(&entry.name), s(kib)),
            run_button(
                tr0("msg.load_button", "[Load]"),
                format!("/schem load {}", quote_arg(&entry.name)),
                GREEN,
            ),
        ]));
    }
    lines.push(row(vec![
        pager("/schem list", page + 1, pages),
        run_button(s("[Folder]"), "/schem folder".into(), AQUA),
    ]));
    send(host, player, lines);
    Ok((end - start) as i32)
}

fn load(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let Some(file) = arg_str(cmd, "file").map(str::trim) else {
        return Err(fail(tr1(
            "msg.bad_arg",
            "Invalid value: %s",
            s("missing file name"),
        )));
    };
    if plan::check_file_query(file).is_err() {
        return Err(fail(tr1(
            "msg.file_not_found",
            "File '%s' was not found in config/schematics. Open /schem list or /schem folder.",
            s(file),
        )));
    }
    let origin = arg_pos(cmd, "pos").unwrap_or_else(|| player_block_pos(host, player));
    let dim = player_dim(host, player);
    let dir = schematics_dir(host);
    let bytes = match read_schematic_file(&dir, file) {
        Ok(bytes) => bytes,
        Err(e) if e.starts_with("larger than") => {
            return Err(fail(tr2(
                "msg.file_too_large",
                "File '%s' is larger than the %s MiB limit.",
                s(file),
                s(DEFAULT_MAX_FILE_BYTES >> 20),
            )));
        }
        Err(e) if e == "not found" => {
            return Err(fail(tr1(
                "msg.file_not_found",
                "File '%s' was not found in config/schematics. Open /schem list or /schem folder.",
                s(file),
            )));
        }
        Err(e) => {
            return Err(fail(tr2(
                "msg.load_failed",
                "Could not load %s: %s",
                s(file),
                s(e),
            )));
        }
    };
    let (schem, format) = formats::load_pure(&bytes, DEFAULT_MAX_UNPACKED).map_err(|e| {
        fail(tr2(
            "msg.load_failed",
            "Could not load %s: %s",
            s(file),
            s(e),
        ))
    })?;
    let size = schematic_size(&schem);
    let litematic_version = if matches!(format, Format::Litematic) {
        schem.version
    } else {
        0
    };
    let format_name = format.name();
    let placement = Placement::new(file.to_string(), schem, origin).map_err(|e| {
        fail(tr2(
            "msg.load_failed",
            "Could not load %s: %s",
            s(file),
            s(e),
        ))
    })?;
    let layer_mode = prefs.default_layer(origin[1]);
    let mut session = Session::build(
        host,
        placement,
        format_name.clone(),
        litematic_version,
        dim.clone(),
        layer_mode,
        prefs.include_fluids,
    )
    .map_err(|e| fail(tr2("msg.load_failed", "Could not load %s: %s", s(file), s(e))))?;
    let blocks = session.plan.all().blocks;
    session.source_hash = fnv1a64(&bytes);
    let uuid = player.uuid();
    let mut store = Store::lock(&shared.store);
    store.ensure_saved_loaded(host);
    // A player's saved hologram look comes back with the schematic, so a phone does not have to
    // re-set alpha, radius and colours on every join.
    store.ensure_holo_loaded(host);
    if let Some(look) = store.holo_saved.get(&uuid).copied() {
        session.holo_mode_override = Some(look.mode);
        session.holo_placed_override = Some(look.placed);
        session.holo_tint_override = Some(look.tint);
        session.holo_frame_override = Some(look.frame);
        session.holo_alpha_override = Some(look.alpha);
        session.holo_radius_override = Some(look.radius);
    }
    session.load_id = store.allocate_load_id();
    let now = store.tick;
    update_hud(host, player, &mut session, prefs, now, true);
    let mut extra = loaded_quick_lines(&session, prefs);
    store.sessions.insert(uuid, session);
    store.mark_saved(uuid, now);
    if let Err(e) = store.flush_saved(host) {
        extra.push(colored(tr1("msg.export_failed", "Export failed: %s", s(e)), RED));
    }
    drop(store);
    shared.holo.sync_player(shared, host, player, prefs, true);

    let mut lines = vec![colored(
        tr10(
            "msg.loaded",
            "Loaded %s (%s, %sx%sx%s, %s blocks) at %s, %s, %s in %s.",
            s(file),
            s(&format_name),
            s(size[0]),
            s(size[1]),
            s(size[2]),
            s(blocks),
            s(origin[0]),
            s(origin[1]),
            s(origin[2]),
            s(&dim),
        ),
        GREEN,
    )];
    lines.append(&mut extra);
    send(host, Some(player), lines);
    Ok(1)
}

fn unload(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, _prefs) = player_guard(shared, host, cmd)?;
    let uuid = player.uuid();
    let mut store = Store::lock(&shared.store);
    store.ensure_saved_loaded(host);
    let now = store.tick;
    let dim = store
        .sessions
        .get(&uuid)
        .map(|s| s.dimension.clone())
        .unwrap_or_else(|| player_dim(host, player));
    if let Some(mut old) = store.sessions.remove(&uuid)
        && old.sidebar_shown
    {
        let _ = player.set_sidebar(host, None);
        old.sidebar_shown = false;
    }
    store.mark_saved(uuid, now);
    let flush_err = store.flush_saved(host).err();
    drop(store);
    shared.holo.send_cleared(shared, host, player, dim);
    let mut lines = vec![tr0(
        "msg.unloaded",
        "Placement unloaded; personal HUD and hologram cleared.",
    )];
    if let Some(e) = flush_err {
        lines.push(colored(tr1("msg.export_failed", "Export failed: %s", s(e)), RED));
    }
    send(host, Some(player), lines);
    Ok(1)
}

#[allow(clippy::too_many_lines)]
fn info_lines(session: &Session, prefs: Prefs) -> Vec<Text> {
    let p = &session.placement;
    let schem = &p.schematic;
    let size = schematic_size(schem);
    let (lo, hi) = p.bounds();
    let scope = session.scope();
    let summary = session.summary(session.effective_sort(prefs));
    let (y_lo, y_hi) = session.plan.world_y();
    let name = if schem.metadata.name.is_empty() {
        p.file_name.as_str()
    } else {
        schem.metadata.name.as_str()
    };
    let author = if schem.metadata.author.is_empty() {
        "—"
    } else {
        schem.metadata.author.as_str()
    };
    let mut out = vec![
        heading(tr1("msg.info_header", "Placement - %s", s(&p.file_name))),
        tr2("msg.info_author", "Name: %s | Author: %s", s(name), s(author)),
        tr2(
            "msg.info_format",
            "Format: %s | DataVersion: %s",
            s(&session.format_name),
            s(schem.data_version),
        ),
        tr5(
            "msg.info_size",
            "Size: %sx%sx%s | Blocks (scope / all): %s / %s",
            s(size[0]),
            s(size[1]),
            s(size[2]),
            s(scope.blocks),
            s(session.plan.all().blocks),
        ),
        tr9(
            "msg.info_origin",
            "Origin: %s, %s, %s | Bounds: %s,%s,%s -> %s,%s,%s",
            s(p.origin[0]),
            s(p.origin[1]),
            s(p.origin[2]),
            s(lo[0]),
            s(lo[1]),
            s(lo[2]),
            s(hi[0]),
            s(hi[1]),
            s(hi[2]),
        ),
        tr2(
            "msg.info_transform",
            "Rotation: %s deg | Mirror: %s",
            s(u16::from(p.rotation.quarter_turns()) * 90),
            mirror_label(p.mirror),
        ),
        tr3(
            "msg.info_layer",
            "Layer mode: %s | Non-empty layers: %s | Dimension: %s",
            layer_label(session.layer_mode),
            s(format!("{y_lo}..{y_hi}")),
            s(&session.dimension),
        ),
        tr5(
            "msg.info_items",
            "Items: %s units across %s types | To gather: %s units | Shulkers: %s | Double chests: %s",
            s(summary.total_units),
            s(summary.rows.len()),
            s(summary.to_gather_units),
            s(summary.shulker_boxes),
            s(summary.double_chests),
        ),
    ];
    if scope.unresolved_units > 0 {
        out.push(colored(
            tr2(
                "msg.info_unresolved",
                "Unresolved block states: %s units across %s states (run /schem materials to list).",
                s(scope.unresolved_units),
                s(scope.unresolved.len()),
            ),
            YELLOW,
        ));
    }
    if session.plan.overlapping_regions {
        out.push(colored(
            tr0(
                "msg.info_overlaps",
                "Multiple regions overlap; overlaps are deduplicated exactly (later non-air regions win).",
            ),
            GRAY,
        ));
    }
    out.push(holo::info_summary(session, prefs));
    out.extend(controls_lines(session, prefs));
    out
}

fn info_cmd(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let lines = with_session(shared, host, player, prefs, |session, _| {
        Ok(info_lines(session, prefs))
    })?;
    let count = lines.len() as i32;
    send(host, Some(player), lines);
    Ok(count)
}

fn dashboard(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let uuid = player.uuid();
    let mut store = Store::lock(&shared.store);
    let now = store.tick;
    let Some(session) = store.sessions.get_mut(&uuid) else {
        drop(store);
        send(host, Some(player), help_lines());
        return Ok(0);
    };
    if session.inv_dirty {
        session.refresh_carried(host, player);
    }
    update_hud(host, player, session, prefs, now, true);
    // Default `/schem` is one phone screen; `[Details]` (`/schem holo details`) expands sliders,
    // and `/schem info` (or expanded mode) includes the full text summary above the same panel.
    let lines = if session.panel_compact {
        unified_panel_lines(session, prefs)
    } else {
        info_lines(session, prefs)
    };
    drop(store);
    let count = lines.len() as i32;
    send(host, Some(player), lines);
    Ok(count)
}

fn render_materials(
    host: &mut dyn ServerHost,
    player: PlayerRef,
    session: &Session,
    prefs: Prefs,
    all_layers: bool,
    asked_page: usize,
) -> i32 {
    let sort = session.effective_sort(prefs);
    let scope = if all_layers {
        session.plan.all().clone()
    } else {
        session.scope()
    };
    let summary = plan::gather(
        &scope.items,
        &session.carried,
        &|id| session.items.stack_of(id),
        sort,
    );
    let scope_text = if all_layers {
        tr0("msg.scope_all", "all layers")
    } else {
        tr1(
            "msg.scope_layer",
            "layer scope %s",
            layer_label(session.layer_mode),
        )
    };
    let base = if all_layers {
        "/schem materials all"
    } else {
        "/schem materials"
    };
    let (page, pages, start, end) = page_window(
        summary.rows.len(),
        asked_page.saturating_sub(1),
        MATERIAL_PAGE_SIZE,
    );
    let mut lines = vec![
        heading(tr4(
            "msg.materials_header",
            "Materials (%s, sort: %s) - page %s/%s",
            scope_text,
            sort_label(sort),
            s(page + 1),
            s(pages),
        )),
        tr6(
            "msg.materials_summary",
            "Total %s | Carried (usable) %s | To gather %s | Shulkers %s (still %s) | Double chests %s",
            s(summary.total_units),
            s(summary.useful_carried_units),
            s(summary.to_gather_units),
            s(summary.shulker_boxes),
            s(summary.remaining_shulker_boxes),
            s(summary.double_chests),
        ),
    ];
    if summary.rows.is_empty() {
        lines.push(colored(
            tr0("msg.materials_empty", "Nothing to gather in this scope."),
            GREEN,
        ));
    }
    for r in &summary.rows[start..end] {
        let display = session.items.name_of(&r.item);
        let have = r.carried.min(r.total);
        let line = tr7(
            "msg.materials_row",
            "%s: need %s (%s) | have %s | left %s (%s, %s shulkers)",
            s(truncate_chars(&display, 28)),
            s(r.total),
            s(compact_stacks(r.total, r.need.stack_size)),
            s(have),
            s(r.to_gather),
            s(compact_stacks(r.to_gather, r.remaining.stack_size)),
            s(r.remaining.shulker_boxes),
        );
        lines.push(colored(
            line,
            if r.to_gather == 0 {
                GREEN
            } else if have > 0 {
                YELLOW
            } else {
                WHITE
            },
        ));
    }
    if !scope.unresolved.is_empty() {
        for (state, &count) in scope.unresolved.iter().take(3) {
            lines.push(colored(
                tr2(
                    "msg.materials_unresolved",
                    "Unresolved: %s x%s",
                    s(truncate_chars(state, 42)),
                    s(count),
                ),
                RED,
            ));
        }
    }
    let toggle_scope = if all_layers {
        run_button(tr0("msg.ctl_layer", "[Layers]"), "/schem materials".into(), AQUA)
    } else {
        run_button(tr0("msg.ctl_all", "[All]"), "/schem materials all".into(), AQUA)
    };
    lines.push(row(vec![
        run_button(
            tr1("msg.sort_button", "[Sort: %s]", sort_label(sort)),
            "/schem sort".into(),
            GOLD,
        ),
        toggle_scope,
        pager(base, page + 1, pages),
    ]));
    let n = (end - start) as i32;
    send(host, Some(player), lines);
    n
}

fn materials(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let all_layers = cmd.literals.iter().any(|l| l == "all");
    let page = arg_int(cmd, "page").unwrap_or(1).max(1) as usize;
    let uuid = player.uuid();
    let mut store = Store::lock(&shared.store);
    let now = store.tick;
    let Some(session) = store.sessions.get_mut(&uuid) else {
        return Err(fail(no_placement()));
    };
    session.refresh_carried(host, player);
    update_hud(host, player, session, prefs, now, false);
    let n = render_materials(host, player, session, prefs, all_layers, page);
    Ok(n)
}

fn sort(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let uuid = player.uuid();
    let mut store = Store::lock(&shared.store);
    let now = store.tick;
    let Some(session) = store.sessions.get_mut(&uuid) else {
        return Err(fail(no_placement()));
    };
    let next = match session.effective_sort(prefs) {
        MaterialSort::ToGather => MaterialSort::Total,
        MaterialSort::Total => MaterialSort::Name,
        MaterialSort::Name => MaterialSort::ToGather,
    };
    session.sort_override = Some(next);
    session.invalidate_hud();
    update_hud(host, player, session, prefs, now, true);
    Ok(render_materials(host, player, session, prefs, false, 1))
}

fn layers(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, _prefs) = player_guard(shared, host, cmd)?;
    let uuid = player.uuid();
    let store = Store::lock(&shared.store);
    let Some(session) = store.sessions.get(&uuid) else {
        return Err(fail(no_placement()));
    };
    let total = session.plan.layers().len();
    if total == 0 {
        drop(store);
        send(
            host,
            Some(player),
            vec![tr0(
                "msg.layers_empty",
                "This placement has no non-air blocks.",
            )],
        );
        return Ok(0);
    }
    let asked = arg_int(cmd, "page").unwrap_or(1).max(1) as usize;
    let (page, pages, start, end) = page_window(total, asked.saturating_sub(1), LAYER_PAGE_SIZE);
    let mut lines = vec![heading(tr3(
        "msg.layers_header",
        "Non-empty layers (%s) - page %s/%s",
        s(total),
        s(page + 1),
        s(pages),
    ))];
    for layer in session.plan.layers().skip(start).take(end - start) {
        let y = layer.y;
        lines.push(row(vec![
            tr3(
                "msg.layers_row",
                "Y=%s: %s blocks, %s item units ",
                s(y),
                s(layer.totals.blocks),
                s(layer.totals.item_units),
            ),
            run_button(
                tr0("msg.view_button", "[View]"),
                format!("/schem layer at {y}"),
                GREEN,
            ),
        ]));
    }
    lines.push(row(vec![
        pager("/schem layers", page + 1, pages),
        run_button(tr0("msg.ctl_here", "[Origin here]"), "/schem layer here".into(), AQUA),
        run_button(tr0("msg.ctl_all", "[All]"), "/schem layer all".into(), AQUA),
    ]));
    drop(store);
    send(host, Some(player), lines);
    Ok((end - start) as i32)
}

fn no_placement() -> Text {
    tr0(
        "msg.no_placement",
        "No schematic loaded. Use /schem list or /schem load <file>.",
    )
}

fn out_of_world() -> Text {
    tr0(
        "msg.out_of_world",
        "That transform would leave the buildable world; placement was kept unchanged.",
    )
}

/// Apply `edit` to the caller's placement; on success rebuild caches, debounce-save and refresh HUD.
fn with_session<T>(
    shared: &Arc<Shared>,
    host: &mut dyn ServerHost,
    player: PlayerRef,
    prefs: Prefs,
    edit: impl FnOnce(&mut Session, &dyn Host) -> Result<T, Box<Text>>,
) -> Result<T, Box<Text>> {
    let uuid = player.uuid();
    let mut store = Store::lock(&shared.store);
    let now = store.tick;
    let out = {
        let Some(session) = store.sessions.get_mut(&uuid) else {
            return Err(fail(no_placement()));
        };
        // Reborrow `&mut dyn ServerHost` as `&dyn Host` only for `edit`, then release it before
        // `update_hud` needs `&mut dyn ServerHost` again (closures never capture outer `host`).
        let out = edit(session, host)?;
        // `Session::to_saved` reads only placement + layer mode, so refreshing the HUD before
        // releasing the `&mut Session` borrow keeps `Store::mark_saved(&mut self)` borrow-safe.
        update_hud(host, player, session, prefs, now, true);
        // Take the look while the session is still borrowed; the table is updated below, after
        // that borrow ends, so the store is not borrowed twice at once.
        let look = session.holo_look(uuid, prefs);
        (out, look)
    };
    let (out, look) = out;
    store.remember_holo(uuid, look);
    store.mark_saved(uuid, now);
    if store.holo_dirty && now.saturating_sub(store.last_holo_tick) >= HOLO_SAVE_TICKS {
        store.last_holo_tick = now;
        let _ = store.flush_holo(host);
    }
    drop(store);
    shared.holo.sync_player(shared, host, player, prefs, true);
    Ok(out)
}

fn origin_panel_lines(session: &Session) -> Vec<Text> {
    let o = session.placement.origin;
    let st = session.move_step;
    let nudge = |dx: i32, dy: i32, dz: i32, label: &str| {
        run_button(
            s(label),
            format!("/schem origin move {dx} {dy} {dz}"),
            AQUA,
        )
    };
    vec![
        tr3(
            "msg.origin_set",
            "Origin set to %s, %s, %s.",
            s(o[0]),
            s(o[1]),
            s(o[2]),
        ),
        tr1(
            "msg.move_title",
            "Tap to nudge origin (step %s):",
            s(st),
        ),
        row(vec![
            nudge(-st, 0, 0, &format!("-X {st}")),
            nudge(st, 0, 0, &format!("+X {st}")),
            nudge(0, st, 0, &format!("+Y {st}")),
            nudge(0, -st, 0, &format!("-Y {st}")),
            nudge(0, 0, -st, &format!("-Z {st}")),
            nudge(0, 0, st, &format!("+Z {st}")),
        ]),
        row(vec![
            run_button(s("[Step 1]"), "/schem step 1".into(), GOLD),
            run_button(s("[Step 4]"), "/schem step 4".into(), GOLD),
            run_button(s("[Step 8]"), "/schem step 8".into(), GOLD),
            run_button(s("[Step 16]"), "/schem step 16".into(), GOLD),
            run_button(
                tr0("msg.ctl_origin_feet", "[Build at feet]"),
                "/schem origin here".into(),
                GREEN,
            ),
            run_button(
                tr0("msg.ctl_on_ground", "[On ground]"),
                "/schem origin ground".into(),
                GREEN,
            ),
            run_button(s("[Ground -1]"), "/schem origin ground -1".into(), AQUA),
            run_button(tr0("msg.ctl_holo_panel", "[Panel]"), "/schem holo".into(), AQUA),
            run_button(tr0("msg.ctl_info", "[Panel]"), "/schem".into(), GRAY),
        ]),
    ]
}

fn origin_panel(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let lines = with_session(shared, host, player, prefs, |s, _| Ok(origin_panel_lines(s)))?;
    send(host, Some(player), lines);
    Ok(1)
}

fn set_origin_and_layers(session: &mut Session, host: &dyn Host, prefs: Prefs, new_origin: [i32; 3]) -> Result<(), Box<Text>> {
    let old_origin = session.placement.origin;
    // Keep the layer anchor relative: compute in i64 so extreme origins cannot wrap before clamping.
    let actual_dy = i64::from(new_origin[1]) - i64::from(old_origin[1]);
    let shifted = if actual_dy != 0 {
        shift_mode_clamped(session.layer_mode, actual_dy)
    } else {
        session.layer_mode
    };
    session
        .placement
        .set_origin(new_origin)
        .map_err(|_| fail(out_of_world()))?;
    if shifted != session.layer_mode {
        session.layer_mode = shifted;
    }
    session.rebuild(host, prefs.include_fluids);
    Ok(())
}

pub fn shift_mode_clamped(mode: LayerMode, dy: i64) -> LayerMode {
    // `i64::from(y) + dy` can itself overflow i64 for extreme `dy`; saturate in i64 first, then
    // clamp monotonically to i32 (monotonic clamping preserves `a <= b` for `Range`).
    let add = |y: i32| -> i32 {
        i64::from(y)
            .saturating_add(dy)
            .clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
    };
    match mode {
        LayerMode::All => LayerMode::All,
        LayerMode::Single(y) => LayerMode::Single(add(y)),
        LayerMode::Above(y) => LayerMode::Above(add(y)),
        LayerMode::Below(y) => LayerMode::Below(add(y)),
        LayerMode::Range(a, b) => LayerMode::Range(add(a), add(b)),
    }
}

fn origin_here(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let pos = player_block_pos(host, player);
    let lines = with_session(shared, host, player, prefs, |session, host| {
        set_origin_and_layers(session, host, prefs, pos)?;
        Ok(origin_panel_lines(session))
    })?;
    send(host, Some(player), lines);
    Ok(1)
}

/// Highest walkable surface at the player's column (`feet+2` down to `feet-16`, at most 19
/// resident block reads; unloaded cells count as non-solid, never loading chunks).
pub fn ground_surface_y(host: &dyn Host, player: PlayerRef) -> i32 {
    let feet = player_block_pos(host, player);
    let Some(level) = player.level(host) else {
        return feet[1];
    };
    pick_ground_y(
        feet[1],
        2,
        16,
        |y| {
            level.block_state(host, [feet[0], y, feet[2]]).is_some_and(|st| {
                let states = host.block_states();
                states.is_air(st).unwrap_or(false) || states.replaceable(st).unwrap_or(false)
            })
        },
        |y| {
            level.block_state(host, [feet[0], y, feet[2]]).is_some_and(|st| {
                let states = host.block_states();
                !states.is_air(st).unwrap_or(true) && !states.replaceable(st).unwrap_or(false)
            })
        },
    )
}

fn apply_ground_origin(
    session: &mut Session,
    host: &dyn Host,
    prefs: Prefs,
    feet: [i32; 3],
    surface_y: i32,
    dy: i32,
) -> Result<([i32; 3], i32), Box<Text>> {
    let lowest = session
        .plan
        .non_empty_y()
        .map(|(lo, _)| lo)
        .unwrap_or_else(|| session.placement.bounds().0[1]);
    let next_y = ground_origin_y(surface_y, dy, session.placement.origin[1], lowest)
        .ok_or_else(|| fail(out_of_world()))?;
    let next = [feet[0], next_y, feet[2]];
    set_origin_and_layers(session, host, prefs, next)?;
    Ok((next, surface_y))
}

fn origin_ground(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let dy = arg_int(cmd, "dy").unwrap_or(0).clamp(-16, 16);
    let feet = player_block_pos(host, player);
    let surface = ground_surface_y(host, player);
    let lines = with_session(shared, host, player, prefs, |session, host| {
        let (now, surface_y) = apply_ground_origin(session, host, prefs, feet, surface, dy)?;
        let mut out = vec![colored(
            tr5(
                "msg.origin_grounded",
                "Grounded on Y=%s (dy %s): origin %s, %s, %s (lowest non-empty layer aligned).",
                s(surface_y),
                s(dy),
                s(now[0]),
                s(now[1]),
                s(now[2]),
            ),
            GREEN,
        )];
        out.extend(origin_panel_lines(session).into_iter().skip(1));
        Ok(out)
    })?;
    send(host, Some(player), lines);
    Ok(1)
}

fn origin_set(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let pos = arg_pos(cmd, "pos").ok_or_else(|| fail(tr1("msg.bad_arg", "Invalid value: %s", s("pos"))))?;
    let lines = with_session(shared, host, player, prefs, |session, host| {
        set_origin_and_layers(session, host, prefs, pos)?;
        Ok(origin_panel_lines(session))
    })?;
    send(host, Some(player), lines);
    Ok(1)
}

fn origin_move(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let d = [
        arg_int(cmd, "dx").unwrap_or(0),
        arg_int(cmd, "dy").unwrap_or(0),
        arg_int(cmd, "dz").unwrap_or(0),
    ];
    let lines = with_session(shared, host, player, prefs, |session, host| {
        let old = session.placement.origin;
        let mut next = [0; 3];
        for i in 0..3 {
            let v = i64::from(old[i]) + i64::from(d[i]);
            next[i] = i32::try_from(v).map_err(|_| fail(out_of_world()))?;
        }
        set_origin_and_layers(session, host, prefs, next)?;
        let now = session.placement.origin;
        let mut out = vec![colored(
            tr6(
                "msg.origin_moved",
                "Moved by %s, %s, %s -> origin %s, %s, %s.",
                s(d[0]),
                s(d[1]),
                s(d[2]),
                s(now[0]),
                s(now[1]),
                s(now[2]),
            ),
            GREEN,
        )];
        out.extend(origin_panel_lines(session).into_iter().skip(1));
        Ok(out)
    })?;
    send(host, Some(player), lines);
    Ok(1)
}

fn step_size(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let step = arg_int(cmd, "blocks").unwrap_or(1).clamp(1, 64);
    let lines = with_session(shared, host, player, prefs, |session, _| {
        session.move_step = step;
        Ok(origin_panel_lines(session))
    })?;
    send(host, Some(player), lines);
    Ok(step)
}

pub fn parse_rotation_arg(text: &str, current: Rotation) -> Option<Rotation> {
    match text.trim().to_ascii_lowercase().as_str() {
        "next" => Some(current.then(Rotation::Clockwise90)),
        "prev" | "back" => Some(current.then(Rotation::CounterClockwise90)),
        other => Rotation::parse(other),
    }
}

fn rotate(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let arg = arg_str(cmd, "deg").map(str::to_string);
    let (deg, lines) = with_session(shared, host, player, prefs, |session, host| {
        let current = session.placement.rotation;
        let next = match arg.as_deref() {
            None => current.then(Rotation::Clockwise90),
            Some(raw) => parse_rotation_arg(raw, current)
                .ok_or_else(|| fail(tr1("msg.bad_arg", "Invalid value: %s", s(raw))))?,
        };
        // The tree's `schem rotate` with no argument turns one quarter from where it is, so the
        // placement steps rather than being set to a fixed value.
        match arg {
            None => session.placement.turn_about_centre(Rotation::Clockwise90),
            Some(_) => session.placement.set_rotation_about_centre(next),
        }
        .map_err(|_| fail(out_of_world()))?;
        session.rebuild(host, prefs.include_fluids);
        let deg = u16::from(next.quarter_turns()) * 90;
        let mut lines = vec![colored(
            tr1("msg.rotated", "Rotation: %s deg.", s(deg)),
            GREEN,
        )];
        lines.extend(controls_lines(session, prefs).into_iter().take(4));
        Ok((deg, lines))
    })?;
    send(host, Some(player), lines);
    Ok(i32::from(deg))
}

pub fn parse_mirror_arg(text: &str) -> Option<Mirror> {
    match text.trim().to_ascii_lowercase().as_str() {
        "flip-z" | "flip_z" | "z" | "lr" | "left_right" => Some(Mirror::LeftRight),
        "flip-x" | "flip_x" | "x" | "fb" | "front_back" => Some(Mirror::FrontBack),
        "none" | "off" | "0" => Some(Mirror::None),
        _ => None,
    }
}

fn mirror(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let arg = arg_str(cmd, "axis").map(str::to_string);
    let lines = with_session(shared, host, player, prefs, |session, host| {
        let next = match arg.as_deref() {
            None => plan::cycle_mirror(session.placement.mirror),
            Some(raw) => parse_mirror_arg(raw)
                .ok_or_else(|| fail(tr1("msg.bad_arg", "Invalid value: %s", s(raw))))?,
        };
        session
            .placement
            .set_mirror_about_centre(next)
            .map_err(|_| fail(out_of_world()))?;
        session.rebuild(host, prefs.include_fluids);
        let mut lines = vec![colored(
            tr1("msg.mirrored", "Mirror: %s.", mirror_label(next)),
            GREEN,
        )];
        lines.push(row(vec![
            run_button(s("[None]"), "/schem mirror none".into(), YELLOW),
            run_button(s("[Flip Z]"), "/schem mirror flip-z".into(), YELLOW),
            run_button(s("[Flip X]"), "/schem mirror flip-x".into(), YELLOW),
        ]));
        Ok(lines)
    })?;
    send(host, Some(player), lines);
    Ok(1)
}

fn current_anchor_y(session: &Session, player_y: i32) -> i32 {
    match session.layer_mode {
        LayerMode::Single(y) | LayerMode::Above(y) | LayerMode::Below(y) => y,
        LayerMode::Range(a, _) => a,
        LayerMode::All => session
            .plan
            .nearest_non_empty(player_y)
            .unwrap_or(player_y),
    }
}

/// Whether moving the layer has to leave the "all layers" display too.
///
/// A step is an explicit request to look at one storey. If the saved display preference pinned
/// the ghost to `All`, changing the build layer still drew every storey, so Prev/Next looked like
/// nothing happened (the phone report: "every layer shows"). `/schem layer step` always answered
/// this; the Controls buttons did not, which is the bug this reader closes for both: one place
/// decides, so the chat command and the touch button cannot drift apart again.
fn leave_all_for_step(effective: HoloMode) -> Option<HoloMode> {
    (effective == HoloMode::All).then_some(HoloMode::Layer)
}

fn reanchor(mode: LayerMode, y: i32) -> LayerMode {
    match mode {
        LayerMode::All | LayerMode::Single(_) => LayerMode::Single(y),
        LayerMode::Above(_) => LayerMode::Above(y),
        LayerMode::Below(_) => LayerMode::Below(y),
        LayerMode::Range(a, b) => {
            let span = (i64::from(b) - i64::from(a)).unsigned_abs().saturating_add(1);
            let top = i64::from(y) + span.min(64) as i64 - 1;
            LayerMode::Range(y, top.min(i64::from(i32::MAX)) as i32)
        }
    }
}

/// Feet-relative Y coordinate: `"~"` = `feet_y`, `"~+2"` / `"~2"` / `"~-3"` = `feet_y + delta`,
/// or an absolute `i32` (`"-60"`). Overflow is rejected (`None`), never wrapped.
pub fn parse_rel_y(raw: &str, feet_y: i32) -> Option<i32> {
    let raw = raw.trim();
    if let Some(rest) = raw.strip_prefix('~') {
        let delta: i64 = if rest.is_empty() { 0 } else { rest.parse().ok()? };
        return i32::try_from(i64::from(feet_y) + delta).ok();
    }
    raw.parse::<i32>().ok()
}

pub fn resolve_layer_arg(
    raw: &str,
    current: LayerMode,
    step_anchor: i32,
    feet_y: i32,
    prefs: Prefs,
    plan: &plan::PlacementPlan,
) -> Result<LayerMode, String> {
    let lower = raw.trim().to_ascii_lowercase();
    let single_base = if current == LayerMode::All {
        LayerMode::Single(step_anchor)
    } else {
        current
    };
    match lower.as_str() {
        "all" => Ok(LayerMode::All),
        "here" | "~" | "feet" => Ok(reanchor(single_base, feet_y)),
        "single" => Ok(LayerMode::Single(feet_y)),
        "above" => Ok(LayerMode::Above(feet_y)),
        "below" => Ok(LayerMode::Below(feet_y)),
        "range" => Ok(plan::layer_from_kind(4, feet_y, prefs.range_span)),
        "next" => Ok(reanchor(
            single_base,
            plan.step_layer(step_anchor, 1, prefs.skip_empty_layers),
        )),
        "prev" | "previous" => Ok(reanchor(
            single_base,
            plan.step_layer(step_anchor, -1, prefs.skip_empty_layers),
        )),
        other => {
            // Bare `~±N`, `+N` is not absolute (only `~+N` or signed `-N` / digits).
            if other.starts_with('~') {
                return parse_rel_y(other, feet_y)
                    .map(LayerMode::Single)
                    .ok_or_else(|| format!("invalid feet-relative Y {raw:?}"));
            }
            if let Some((kind, rest)) = other.split_once(':')
                && matches!(kind, "single" | "at" | "above" | "below" | "range")
                && (rest.contains('~') || rest.contains(".."))
            {
                let norm = rest.replace("..", ":");
                let mut parts = norm.split(':');
                let rel = |p: Option<&str>| -> Result<String, String> {
                    parse_rel_y(p.unwrap_or(""), feet_y)
                        .map(|y| y.to_string())
                        .ok_or_else(|| format!("invalid feet-relative Y in {raw:?}"))
                };
                let canon = match kind {
                    "range" => format!("range:{}:{}", rel(parts.next())?, rel(parts.next())?),
                    "at" => format!("single:{}", rel(parts.next())?),
                    _ => format!("{kind}:{}", rel(parts.next())?),
                };
                if parts.next().is_some() {
                    return Err(format!("trailing fields in {raw:?}"));
                }
                return plan::parse_layer_token(&canon);
            }
            if let Some(y) = parse_rel_y(other, feet_y).filter(|_| {
                other.starts_with('-') || other.bytes().all(|b| b.is_ascii_digit())
            }) {
                return Ok(LayerMode::Single(y));
            }
            plan::parse_layer_token(other)
        }
    }
}

fn layer_panel_lines(session: &Session) -> Vec<Text> {
    let (lo, hi) = session.plan.world_y();
    vec![
        tr3(
            "msg.layer_set",
            "Layer mode: %s (world Y %s..%s).",
            layer_label(session.layer_mode),
            s(lo),
            s(hi),
        ),
        row(vec![
            run_button(tr0("msg.prev", "[< Prev]"), "/schem layer step -1".into(), GREEN),
            run_button(tr0("msg.next", "[Next >]"), "/schem layer step 1".into(), GREEN),
            run_button(s("[-5]"), "/schem layer step -5".into(), GREEN),
            run_button(s("[+5]"), "/schem layer step 5".into(), GREEN),
        ]),
        row(vec![
            run_button(tr0("msg.ctl_at_feet", "[At feet]"), "/schem layer here".into(), GREEN),
            run_button(s("[Single]"), "/schem layer single".into(), AQUA),
            run_button(s("[Above]"), "/schem layer above".into(), AQUA),
            run_button(s("[Below]"), "/schem layer below".into(), AQUA),
            run_button(s("[Range]"), "/schem layer range".into(), AQUA),
            run_button(tr0("msg.ctl_all", "[All]"), "/schem layer all".into(), GOLD),
            run_button(s("[Y list]"), "/schem layers".into(), YELLOW),
            run_button(tr0("msg.ctl_holo_panel", "[Panel]"), "/schem".into(), AQUA),
        ]),
        verify_line(session),
    ]
}

fn apply_layer(
    shared: &Arc<Shared>,
    host: &mut dyn ServerHost,
    player: PlayerRef,
    prefs: Prefs,
    // The closure only reads the session, so it cannot write. A step that has to leave `All`
    // mode therefore returns the override it wants alongside the layer, and this function
    // applies it while the session is still `&mut`.
    choose: impl FnOnce(&Session, i32, Prefs) -> Result<(LayerMode, Option<HoloMode>), Box<Text>>,
) -> CmdResult {
    let py = player_block_pos(host, player)[1];
    let uuid = player.uuid();
    let mut store = Store::lock(&shared.store);
    let now = store.tick;
    let lines = {
        let Some(session) = store.sessions.get_mut(&uuid) else {
            return Err(fail(no_placement()));
        };
        let (next, override_mode) = choose(session, py, prefs)?;
        if let Some(mode) = override_mode {
            session.holo_mode_override = Some(mode);
        }
        if next != session.layer_mode && session.auto.enabled {
            // Keep enabled but clear stale pause + restart bottom-up window at the new layer.
            session.auto.pause = None;
            session.auto.pause_item = None;
            session.auto.mark_run(now.saturating_sub(20));
            shared.wake_auto();
        }
        session.layer_mode = next;
        session.last_tracked_y = match next {
            LayerMode::Single(y) => Some(y),
            _ => None,
        };
        session.progress = None;
        session.invalidate_hud();
        update_hud(host, player, session, prefs, now, true);
        layer_panel_lines(session)
    };
    store.mark_saved(uuid, now);
    drop(store);
    shared.holo.sync_player(shared, host, player, prefs, true);
    send(host, Some(player), lines);
    Ok(1)
}

fn layer_panel(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    apply_layer(shared, host, player, prefs, |s, _, _| Ok((s.layer_mode, None)))
}

fn layer_set(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let raw = arg_str(cmd, "mode").unwrap_or("").to_string();
    apply_layer(shared, host, player, prefs, |session, py, prefs| {
        let step_anchor = current_anchor_y(session, py);
        let next = resolve_layer_arg(
            &raw,
            session.layer_mode,
            step_anchor,
            py,
            prefs,
            &session.plan,
        )
        .map_err(|_| fail(layer_bad(&raw)))?;
        // `next` / `prev` here are steps by another name, and `/schem layer next` is what the
        // panel's `[Next >]` button taps. A step leaves `All` so it is visible, exactly as
        // `/schem layer step` and the Controls buttons now do; the named display modes
        // (`all`, `range`, ...) are left alone.
        let is_step = matches!(
            raw.trim().to_ascii_lowercase().as_str(),
            "next" | "prev" | "previous"
        );
        let leave_all = if is_step {
            leave_all_for_step(session.effective_holo_mode(prefs))
        } else {
            None
        };
        Ok((next, leave_all))
    })
}

fn layer_at(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let y = arg_int(cmd, "y").ok_or_else(|| fail(tr1("msg.bad_arg", "Invalid value: %s", s("y"))))?;
    apply_layer(shared, host, player, prefs, |_, _, _| {
        Ok((LayerMode::Single(y), None))
    })
}

fn layer_step(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let delta = arg_int(cmd, "delta").unwrap_or(1);
    apply_layer(shared, host, player, prefs, |session, py, prefs| {
        let base = if session.layer_mode == LayerMode::All {
            LayerMode::Single(current_anchor_y(session, py))
        } else {
            session.layer_mode
        };
        let anchor = current_anchor_y(session, py);
        let y = session.plan.step_layer(anchor, delta, prefs.skip_empty_layers);
        // A step must be visible. If the saved display preference pinned the ghost to "all
        // layers", changing the build layer still drew every storey, so Prev/Next looked like
        // nothing happened (the phone report: "every layer shows"). Stepping is an explicit
        // request to look at one layer, so it also leaves `All`; `/schem holo all` restores it.
        Ok((reanchor(base, y), leave_all_for_step(session.effective_holo_mode(prefs))))
    })
}

fn layer_range(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let a = arg_int(cmd, "min").ok_or_else(|| fail(tr1("msg.bad_arg", "Invalid value: %s", s("min"))))?;
    let b = arg_int(cmd, "max").ok_or_else(|| fail(tr1("msg.bad_arg", "Invalid value: %s", s("max"))))?;
    apply_layer(shared, host, player, prefs, |_, _, _| {
        Ok((LayerMode::Range(a.min(b), a.max(b)), None))
    })
}

fn layer_bad(raw: &str) -> Text {
    tr1(
        "msg.layer_bad",
        "Unknown layer mode '%s'. Try here, ~, ~+N, ~-N, <Y>, single, above, below, range, all, next, prev, at <Y>, range <min> <max>, or quoted \"single:~+1\" / \"single:Y\".",
        s(raw),
    )
}

pub fn parse_hud_arg(raw: &str) -> Option<Option<u32>> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "off" | "0" | "none" => Some(Some(0)),
        "sidebar" | "side" | "1" => Some(Some(1)),
        "actionbar" | "bar" | "action" | "2" => Some(Some(2)),
        "both" | "3" => Some(Some(3)),
        "default" | "auto" => Some(None),
        _ => None,
    }
}

fn hud(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let arg = arg_str(cmd, "mode").map(str::to_string);
    let uuid = player.uuid();
    let mut store = Store::lock(&shared.store);
    let now = store.tick;
    let Some(session) = store.sessions.get_mut(&uuid) else {
        return Err(fail(no_placement()));
    };
    let next = match arg.as_deref() {
        None => Some((session.effective_hud(prefs) + 1) % 4),
        Some(raw) => parse_hud_arg(raw)
            .ok_or_else(|| fail(tr1("msg.bad_arg", "Invalid value: %s", s(raw))))?,
    };
    session.hud_mode_override = next;
    session.invalidate_hud();
    update_hud(host, player, session, prefs, now, true);
    let effective = session.effective_hud(prefs);
    drop(store);
    send(
        host,
        Some(player),
        vec![tr1("msg.hud_set", "HUD mode: %s.", hud_mode_label(effective))],
    );
    Ok(effective as i32)
}

fn hud_compact(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let raw = arg_str(cmd, "state").map(str::to_string);
    let uuid = player.uuid();
    let mut store = Store::lock(&shared.store);
    let now = store.tick;
    let Some(session) = store.sessions.get_mut(&uuid) else {
        return Err(fail(no_placement()));
    };
    let next = match raw.as_deref() {
        None => Some(!session.effective_hud_compact(prefs)),
        Some(text) => parse_toggle_arg(text)
            .ok_or_else(|| fail(tr1("msg.bad_arg", "Invalid value: %s", s(text))))?,
    };
    session.hud_compact_override = next;
    session.invalidate_hud();
    update_hud(host, player, session, prefs, now, true);
    let effective = session.effective_hud_compact(prefs);
    drop(store);
    shared.mark_hud_dirty();
    let state = if effective {
        tr0("msg.state_on", "On")
    } else {
        tr0("msg.state_off", "Off")
    };
    send(
        host,
        Some(player),
        vec![tr1("msg.hud_compact_set", "Compact HUD: %s.", state)],
    );
    Ok(1)
}

fn hud_items(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let raw = arg_str(cmd, "scope").map(str::to_string);
    let uuid = player.uuid();
    let mut store = Store::lock(&shared.store);
    let now = store.tick;
    let Some(session) = store.sessions.get_mut(&uuid) else {
        return Err(fail(no_placement()));
    };
    let next = match raw.as_deref().map(|v| v.trim().to_ascii_lowercase()) {
        None => !session.hud_items_layer,
        Some(v) if matches!(v.as_str(), "layer" | "single" | "tracked" | "y") => true,
        Some(v) if matches!(v.as_str(), "all" | "total" | "scope" | "default") => false,
        Some(v) => return Err(fail(tr1("msg.bad_arg", "Invalid value: %s", s(v)))),
    };
    session.hud_items_layer = next;
    session.invalidate_hud();
    update_hud(host, player, session, prefs, now, true);
    drop(store);
    shared.mark_hud_dirty();
    let scope = if next {
        tr0("msg.items_scope_layer", "tracked layer Y")
    } else {
        tr0("msg.items_scope_mode", "layer mode / all layers")
    };
    send(
        host,
        Some(player),
        vec![tr1("msg.hud_items_set", "HUD materials now follow: %s.", scope)],
    );
    Ok(1)
}

pub fn resolve_alpha_override(arg: Option<i32>) -> Result<Option<u32>, ()> {
    match arg {
        None | Some(0) => Ok(None),
        Some(v) if (12..=95).contains(&v) => Ok(Some(v as u32)),
        Some(_) => Err(()),
    }
}

pub fn resolve_radius_override(arg: Option<i32>) -> Result<Option<u32>, ()> {
    match arg {
        None | Some(0) => Ok(None),
        Some(v) if (16..=256).contains(&v) => Ok(Some(v as u32)),
        Some(_) => Err(()),
    }
}

pub fn resolve_holo_mode(raw: &str, current: HoloMode) -> Option<Option<HoloMode>> {
    if matches!(raw.trim().to_ascii_lowercase().as_str(), "toggle" | "cycle" | "next") {
        Some(Some(next_holo_mode(current)))
    } else {
        parse_holo_mode_arg(raw)
    }
}

fn holo_panel(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let lines = with_session(shared, host, player, prefs, |session, _| {
        Ok(unified_panel_lines(session, prefs))
    })?;
    send(host, Some(player), lines);
    Ok(1)
}

fn holo_set(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let raw = arg_str(cmd, "mode").unwrap_or("").to_string();
    let lines = with_session(shared, host, player, prefs, |session, _| {
        let next = resolve_holo_mode(&raw, session.effective_holo_mode(prefs))
            .ok_or_else(|| fail(tr1("msg.bad_arg", "Invalid value: %s", s(&raw))))?;
        session.holo_mode_override = next;
        Ok(unified_panel_lines(session, prefs))
    })?;
    send(host, Some(player), lines);
    Ok(1)
}

fn holo_placed(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let raw = arg_str(cmd, "style").map(str::to_string);
    let lines = with_session(shared, host, player, prefs, |session, _| {
        let next = match raw.as_deref() {
            None => Some(match session.effective_holo_placed(prefs) {
                PlacedStyle::Faint => PlacedStyle::Hidden,
                PlacedStyle::Hidden => PlacedStyle::Faint,
            }),
            Some(text) => parse_placed_arg(text)
                .ok_or_else(|| fail(tr1("msg.bad_arg", "Invalid value: %s", s(text))))?,
        };
        session.holo_placed_override = next;
        Ok(unified_panel_lines(session, prefs))
    })?;
    send(host, Some(player), lines);
    Ok(1)
}

fn resolve_tint_override(
    raw: Option<&str>,
    current: TintMode,
) -> Result<Option<TintMode>, ()> {
    match raw.map(|v| v.trim().to_ascii_lowercase()) {
        None => Ok(Some(next_tint_mode(current))),
        Some(v) if matches!(v.as_str(), "toggle" | "cycle" | "next") => {
            Ok(Some(next_tint_mode(current)))
        }
        Some(v) => parse_tint_arg(&v).ok_or(()),
    }
}

fn resolve_frame_override(
    raw: Option<&str>,
    current: FrameMode,
) -> Result<Option<FrameMode>, ()> {
    match raw.map(|v| v.trim().to_ascii_lowercase()) {
        None => Ok(Some(next_frame_mode(current))),
        Some(v) if matches!(v.as_str(), "toggle" | "cycle" | "next") => {
            Ok(Some(next_frame_mode(current)))
        }
        Some(v) => parse_frame_arg(&v).ok_or(()),
    }
}

fn set_tint(session: &mut Session, next: Option<TintMode>) {
    session.holo_tint_override = next;
    // `SectionKey.tint` changes on sync; also drop client caches immediately.
    session.request_holo_full();
    session.invalidate_hud();
}

fn set_frame(session: &mut Session, next: Option<FrameMode>) {
    session.holo_frame_override = next;
    session.invalidate_hud();
}

fn holo_tint(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let raw = arg_str(cmd, "mode").map(str::to_string);
    let lines = with_session(shared, host, player, prefs, |session, _| {
        let next = resolve_tint_override(raw.as_deref(), session.effective_holo_tint(prefs))
            .map_err(|()| {
                fail(tr1(
                    "msg.bad_arg",
                    "Invalid value: %s",
                    s(raw.as_deref().unwrap_or("")),
                ))
            })?;
        set_tint(session, next);
        Ok(unified_panel_lines(session, prefs))
    })?;
    send(host, Some(player), lines);
    Ok(1)
}

fn holo_frame(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let raw = arg_str(cmd, "mode").map(str::to_string);
    let lines = with_session(shared, host, player, prefs, |session, _| {
        let next = resolve_frame_override(raw.as_deref(), session.effective_holo_frame(prefs))
            .map_err(|()| {
                fail(tr1(
                    "msg.bad_arg",
                    "Invalid value: %s",
                    s(raw.as_deref().unwrap_or("")),
                ))
            })?;
        set_frame(session, next);
        Ok(unified_panel_lines(session, prefs))
    })?;
    send(host, Some(player), lines);
    Ok(1)
}

/// Backwards-compatible v0.3.0 alias: `/schem holo box` toggles Box <-> Layer ring;
/// `on` selects `Box`, `off` selects `Off`, and `layer`/`ring`/`default` also work.
fn holo_box(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let raw = arg_str(cmd, "state").map(str::to_string);
    let lines = with_session(shared, host, player, prefs, |session, _| {
        let current = session.effective_holo_frame(prefs);
        let next = match raw.as_deref().map(|v| v.trim().to_ascii_lowercase()) {
            None => Some(if current == FrameMode::Box {
                FrameMode::Layer
            } else {
                FrameMode::Box
            }),
            Some(v) if matches!(v.as_str(), "layer" | "ring" | "single") => Some(FrameMode::Layer),
            Some(v) if v == "default" => None,
            Some(v) => {
                let on = parse_toggle_arg(&v)
                    .ok_or_else(|| fail(tr1("msg.bad_arg", "Invalid value: %s", s(&v))))?;
                on.map(|yes| {
                    if yes {
                        FrameMode::Box
                    } else {
                        FrameMode::Off
                    }
                })
            }
        };
        set_frame(session, next);
        Ok(unified_panel_lines(session, prefs))
    })?;
    send(host, Some(player), lines);
    Ok(1)
}

fn holo_details(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let lines = with_session(shared, host, player, prefs, |session, _| {
        session.panel_compact = !session.panel_compact;
        Ok(unified_panel_lines(session, prefs))
    })?;
    send(host, Some(player), lines);
    Ok(1)
}

fn holo_alpha(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let raw = arg_int(cmd, "pct");
    let lines = with_session(shared, host, player, prefs, |session, _| {
        session.holo_alpha_override = resolve_alpha_override(raw)
            .map_err(|()| fail(tr1("msg.holo_alpha_bad", "Ghost alpha must be 12..95 (or 0 for Options default); got %s", s(raw.unwrap_or(-1)))))?;
        Ok(unified_panel_lines(session, prefs))
    })?;
    send(host, Some(player), lines);
    Ok(1)
}

fn holo_radius(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let raw = arg_int(cmd, "blocks");
    let lines = with_session(shared, host, player, prefs, |session, _| {
        session.holo_radius_override = resolve_radius_override(raw)
            .map_err(|()| fail(tr1("msg.holo_radius_bad", "Hologram radius must be 16..256 blocks (or 0 for Options default); got %s", s(raw.unwrap_or(-1)))))?;
        Ok(unified_panel_lines(session, prefs))
    })?;
    send(host, Some(player), lines);
    Ok(1)
}

/// `schem holo save`: remember the current look on this device.
///
/// The look was only ever in memory, so every reconnect put the ghost back to the defaults and a
/// builder set alpha, radius and colours again on each join. This writes the choice to
/// `config/schematics/schem_planner.holo.tsv` and says where it went, because a file a player
/// cannot find is not a save.
fn holo_save(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let uuid = player.uuid();
    let mut store = Store::lock(&shared.store);
    store.ensure_holo_loaded(host);
    let Some(session) = store.sessions.get(&uuid) else {
        return Err(fail(no_placement()));
    };
    let look = session.holo_look(uuid, prefs);
    store.remember_holo(uuid, look);
    let result = store.flush_holo(host);
    let path = session::holo_file(host);
    drop(store);
    let lines = match result {
        Ok(()) => vec![
            colored(
                tr0("msg.holo_saved", "Hologram look saved on this device."),
                GREEN,
            ),
            colored(
                tr1(
                    "msg.holo_saved_where",
                    "It returns after you reopen this schematic. File: %s",
                    s(path.display().to_string()),
                ),
                GRAY,
            ),
            colored(
                tr0(
                    "msg.holo_saved_hint",
                    "Turn it off again with /schem holo reset.",
                ),
                GRAY,
            ),
        ],
        Err(e) => vec![colored(
            tr1("msg.holo_save_failed", "Could not save the hologram look: %s", s(e)),
            RED,
        )],
    };
    send(host, Some(player), lines);
    Ok(1)
}

fn holo_reset(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let lines = with_session(shared, host, player, prefs, |session, _| {
        session.holo_mode_override = None;
        session.holo_placed_override = None;
        session.holo_tint_override = None;
        session.holo_frame_override = None;
        session.holo_alpha_override = None;
        session.holo_radius_override = None;
        session.request_holo_full();
        let mut out = vec![colored(
            tr0("msg.holo_reset_done", "Hologram overrides reset to Options > Mods defaults."),
            GREEN,
        )];
        out.extend(unified_panel_lines(session, prefs));
        Ok(out)
    })?;
    send(host, Some(player), lines);
    Ok(1)
}

fn holo_refresh(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let lines = with_session(shared, host, player, prefs, |session, _| {
        session.request_holo_full();
        let mut out = vec![colored(
            tr0("msg.holo_refreshed", "Hologram sections queued for a fresh live-world check."),
            GREEN,
        )];
        out.extend(unified_panel_lines(session, prefs));
        Ok(out)
    })?;
    send(host, Some(player), lines);
    Ok(1)
}

/// Enable / disable auto-place under `Store`; returns `(now, changed_to, note)` after releasing
/// the lock so wakeups and chat sends never run under the session mutex.
fn set_auto_enabled(
    shared: &Arc<Shared>,
    host: &mut dyn ServerHost,
    player: PlayerRef,
    prefs: Prefs,
    want: Option<bool>,
) -> Result<(bool, Text), Box<Text>> {
    if want == Some(true) && !prefs.auto_place_allow {
        return Err(fail(colored(
            tr0(
                "msg.auto_policy_off",
                "Auto-place is disabled in Options > Mods > Litematica > Auto-place.",
            ),
            RED,
        )));
    }
    let uuid = player.uuid();
    let mut store = Store::lock(&shared.store);
    let now = store.tick;
    let Some(session) = store.sessions.get_mut(&uuid) else {
        return Err(fail(no_placement()));
    };
    let next = want.unwrap_or(!session.auto.enabled);
    let mut stopped_mine = None;
    if next {
        session.auto.enabled = true;
        session.auto.pause = None;
        session.auto.pause_item = None;
        // Run on the next server tick immediately.
        session.auto.mark_run(now.saturating_sub(20));
    } else {
        stopped_mine = session.stop_auto();
    }
    let (state_text, _) = auto_state_text(session, prefs);
    session.invalidate_hud();
    update_hud(host, player, session, prefs, now, true);
    drop(store);
    if let Some(mine) = stopped_mine {
        crate::auto_place::clear_mining_host(host, player, mine);
    }
    if next {
        shared.wake_auto();
    } else {
        shared.mark_hud_dirty();
    }
    let note = if next {
        tr0(
            "msg.auto_on_hint",
            "Survival-fair: real plain carried items within reach (empty hand OK); Replace wrong mines at vanilla speed and never breaks block entities or creates items. Auto-place default OFF.",
        )
    } else {
        tr0("msg.auto_off_hint", "Auto-place stopped; no further blocks or items will be touched.")
    };
    let color = if next { GREEN } else { GRAY };
    Ok((
        next,
        colored(state_text.append(s(" - ")).append(note), color),
    ))
}

fn auto_cmd(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let raw = arg_str(cmd, "state").map(str::to_string);
    if matches!(raw.as_deref(), Some("status" | "?")) {
        let lines = with_session(shared, host, player, prefs, |session, _| {
            Ok(auto_panel_lines(session, prefs))
        })?;
        send(host, Some(player), lines);
        return Ok(1);
    }
    let want = match raw.as_deref() {
        None | Some("toggle") => None,
        Some(v) => Some(
            parse_toggle_arg(v)
                .ok_or_else(|| fail(tr1("msg.bad_arg", "Invalid value: %s", s(v))))?
                .unwrap_or(false),
        ),
    };
    let (on, note) = set_auto_enabled(shared, host, player, prefs, want)?;
    let mut lines = vec![note];
    {
        let store = Store::lock(&shared.store);
        if let Some(session) = store.sessions.get(&player.uuid()) {
            if on {
                lines.extend(auto_panel_lines(session, prefs).into_iter().skip(1));
            } else {
                lines.push(row(vec![
                    run_button(tr0("msg.ctl_info", "[Panel]"), "/schem".into(), AQUA),
                    run_button(
                        tr0("msg.ctl_place_once", "[Place once]"),
                        "/schem place once".into(),
                        YELLOW,
                    ),
                ]));
            }
        }
    }
    send(host, Some(player), lines);
    Ok(i32::from(on))
}

fn easy_policy_error() -> Box<Text> {
    fail(colored(
        tr0(
            "msg.easy_policy_off",
            "Easy Place is disabled in Options > Mods > Litematica > Auto-place.",
        ),
        RED,
    ))
}

fn easy_buttons(session: &Session, prefs: Prefs) -> Text {
    let on = session.effective_easy_place(prefs);
    let (label, color) = replace_state_text(on);
    let hold = session.effective_easy_hold(prefs);
    let (hold_label, hold_color) = replace_state_text(hold);
    let allowed = prefs.easy_place_allow;
    row(vec![
        run_button(
            tr1("msg.ctl_easy", "[Easy: %s]", label),
            "/schem easy toggle".into(),
            if !allowed { GRAY } else { color },
        ),
        run_button(
            tr1("msg.ctl_easy_hold", "[Hold: %s]", hold_label),
            "/schem easy hold toggle".into(),
            if !allowed { GRAY } else { hold_color },
        ),
        run_button(
            tr0("msg.auto_btn_replace_default", "[Follow Settings]"),
            "/schem easy default".into(),
            if session.easy.enabled_override.is_some() { AQUA } else { GRAY },
        ),
        run_button(tr0("msg.easy_btn_auto", "[Auto panel]"), "/schem auto".into(), GOLD),
        run_button(tr0("msg.ctl_panel", "[Panel]"), "/schem".into(), WHITE),
    ])
}

fn easy_panel_lines(session: &Session, prefs: Prefs) -> Vec<Text> {
    let on = session.effective_easy_place(prefs);
    let (label, color) = if !prefs.easy_place_allow {
        (tr0("msg.auto_state_blocked", "Off (policy)"), GRAY)
    } else {
        replace_state_text(on)
    };
    let hold = session.effective_easy_hold(prefs);
    let (hold_label, hold_color) = replace_state_text(hold);
    vec![
        tr3(
            "msg.easy_status_line",
            "Easy Place: %s | Hold Use: %s | placed %s",
            colored(label, color),
            colored(hold_label, hold_color),
            s(session.easy.placed_total),
        ),
        colored(
            tr1(
                "msg.easy_rules_line",
                "Aim at a ghost & tap/hold Place (reach <= %s blocks, plain items, empty hand OK). Never breaks wrong blocks; water, chests & signs stay manual.",
                s(prefs.auto_reach_tenths as f64 / 10.0),
            ),
            GRAY,
        ),
        easy_buttons(session, prefs),
    ]
}

/// `/schem easy [on|off|toggle|default|status]`: per-session Easy Place override (`None` follows
/// `easy_place_default`, ON since v0.3.6). `with_session` pushes `HoloSync.easy_on` lock-free.
fn easy_cmd(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let raw = arg_str(cmd, "mode").map(str::to_string);
    if matches!(raw.as_deref(), None | Some("status" | "?")) {
        let lines = with_session(shared, host, player, prefs, |session, _| {
            Ok(easy_panel_lines(session, prefs))
        })?;
        send(host, Some(player), lines);
        return Ok(1);
    }
    if raw.as_deref() == Some("hold") {
        return easy_hold_cmd(shared, host, cmd);
    }
    if !prefs.easy_place_allow {
        return Err(easy_policy_error());
    }
    let lines = with_session(shared, host, player, prefs, |session, _| {
        let current = session.effective_easy_place(prefs);
        let next_override: Option<Option<bool>> = match raw.as_deref() {
            Some("default" | "reset" | "settings") => Some(None),
            Some("toggle") => Some(Some(!current)),
            Some(v) => {
                let parsed = parse_toggle_arg(v)
                    .ok_or_else(|| fail(tr1("msg.bad_arg", "Invalid value: %s", s(v))))?;
                Some(parsed)
            }
            None => None,
        };
        if let Some(ov) = next_override {
            session.easy.enabled_override = ov;
            session.easy.notice = None;
            session.invalidate_hud();
        }
        Ok(vec![easy_buttons(session, prefs)])
    })?;
    send(host, Some(player), lines);
    Ok(1)
}

/// `/schem easy hold [on|off|toggle|default]`: per-session hold-to-build override sent to clients
/// through the existing `HoloSync.easy_hold` field (no wire version change).
fn easy_hold_cmd(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let raw = arg_str(cmd, "state").map(str::to_string);
    if !prefs.easy_place_allow {
        return Err(easy_policy_error());
    }
    let lines = with_session(shared, host, player, prefs, |session, _| {
        let current = session.effective_easy_hold(prefs);
        let next = match raw.as_deref() {
            None | Some("toggle") => Some(!current),
            Some("settings") => None,
            Some(v) => parse_toggle_arg(v)
                .ok_or_else(|| fail(tr1("msg.bad_arg", "Invalid value: %s", s(v))))?,
        };
        session.easy.hold_override = next;
        session.invalidate_hud();
        let hold = session.effective_easy_hold(prefs);
        let (label, color) = replace_state_text(hold);
        Ok(vec![
            tr1(
                "msg.easy_hold_set",
                "Easy Place hold: %s.",
                colored(label, color),
            ),
            easy_buttons(session, prefs),
        ])
    })?;
    send(host, Some(player), lines);
    Ok(1)
}

fn replace_state_text(on: bool) -> (Text, &'static str) {
    if on {
        (tr0("msg.state_on", "On"), GREEN)
    } else {
        (tr0("msg.state_off", "Off"), GRAY)
    }
}

fn auto_panel_lines(session: &Session, prefs: Prefs) -> Vec<Text> {
    let (state, color) = auto_state_text(session, prefs);
    let replace_on = session.effective_replace_wrong(prefs);
    let (replace_label, replace_color) = replace_state_text(replace_on);
    let interval = session.auto.interval(prefs.auto_interval);
    let burst = session.auto.burst(prefs.auto_burst);
    let next_interval = if interval >= 20 { 1 } else { interval + 1 };
    let next_burst = if burst >= 4 { 1 } else { burst + 1 };
    vec![
        tr4(
            "msg.auto_status_line",
            "Auto: %s | every %s ticks | max %s/tick | placed %s",
            colored(state, color),
            s(interval),
            s(burst),
            s(session.auto.placed_total),
        ),
        tr2(
            "msg.auto_replace_line",
            "Replace wrong: %s | replaced %s",
            colored(replace_label.clone(), replace_color),
            s(session.auto.replaced_total),
        ),
        colored(
            tr1(
                "msg.auto_rules_line",
                "Reach <= %s blocks; plain real items (empty hand OK); fair vanilla dig for wrong blocks; fluids / block entities skipped; 1 tx per place.",
                s(prefs.auto_reach_tenths as f64 / 10.0),
            ),
            GRAY,
        ),
        row(vec![
            run_button(
                tr1("msg.auto_btn_replace", "[Replace: %s]", colored(replace_label, replace_color)),
                "/schem auto replace toggle".into(),
                if replace_on { GREEN } else { YELLOW },
            ),
            run_button(
                tr0("msg.auto_btn_replace_default", "[Follow Settings]"),
                "/schem auto replace default".into(),
                if session.auto_replace_wrong_override.is_some() { AQUA } else { GRAY },
            ),
            {
                let easy_on = session.effective_easy_place(prefs);
                let (easy_label, easy_color) = replace_state_text(easy_on);
                run_button(
                    tr1("msg.ctl_easy", "[Easy: %s]", colored(easy_label, easy_color)),
                    "/schem easy toggle".into(),
                    if easy_on { GREEN } else { YELLOW },
                )
            },
        ]),
        row(vec![
            run_button(tr0("msg.auto_btn_on", "[Turn ON]"), "/schem auto on".into(), GREEN),
            run_button(tr0("msg.auto_btn_off", "[Turn OFF]"), "/schem auto off".into(), RED),
            run_button(
                tr0("msg.ctl_place_once", "[Place once]"),
                "/schem place once".into(),
                YELLOW,
            ),
            run_button(
                tr1("msg.auto_btn_interval", "[Every %st]", s(next_interval)),
                format!("/schem auto interval {next_interval}"),
                AQUA,
            ),
            run_button(
                tr1("msg.auto_btn_burst", "[Burst %s]", s(next_burst)),
                format!("/schem auto burst {next_burst}"),
                AQUA,
            ),
            run_button(tr0("msg.ctl_info", "[Panel]"), "/schem".into(), WHITE),
        ]),
    ]
}

/// `/schem auto replace [on|off|toggle|default]`: per-session override of the Settings default (ON).
/// Turning replacement off cancels any active dig after releasing `Store` (crack cleared, slot restored).
fn auto_replace_cmd(
    shared: &Arc<Shared>,
    host: &mut dyn ServerHost,
    cmd: &CommandInvocation,
) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let raw = arg_str(cmd, "mode").map(str::to_string);
    let mut cancelled = None;
    let lines = with_session(shared, host, player, prefs, |session, _| {
        let current = session.effective_replace_wrong(prefs);
        let next_override: Option<Option<bool>> = match raw.as_deref() {
            None | Some("status" | "?") => None,
            Some("default" | "reset" | "settings") => Some(None),
            Some("toggle") => Some(Some(!current)),
            Some(v) => {
                let parsed = parse_toggle_arg(v)
                    .ok_or_else(|| fail(tr1("msg.bad_arg", "Invalid value: %s", s(v))))?;
                Some(Some(parsed.unwrap_or(!current)))
            }
        };
        if let Some(ov) = next_override {
            session.auto_replace_wrong_override = ov;
            if !session.effective_replace_wrong(prefs) {
                cancelled = session.cancel_mining();
            }
            session.invalidate_hud();
        }
        Ok(auto_panel_lines(session, prefs))
    })?;
    if let Some(mine) = cancelled {
        crate::auto_place::clear_mining_host(host, player, mine);
    }
    shared.wake_auto();
    send(host, Some(player), lines);
    Ok(1)
}

fn auto_interval_cmd(
    shared: &Arc<Shared>,
    host: &mut dyn ServerHost,
    cmd: &CommandInvocation,
) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let ticks = arg_int(cmd, "ticks").unwrap_or(2).clamp(1, 20);
    let lines = with_session(shared, host, player, prefs, |session, _| {
        session.auto.interval_override = u32::try_from(ticks).ok();
        session.invalidate_hud();
        Ok(auto_panel_lines(session, prefs))
    })?;
    send(host, Some(player), lines);
    Ok(ticks)
}

fn auto_burst_cmd(
    shared: &Arc<Shared>,
    host: &mut dyn ServerHost,
    cmd: &CommandInvocation,
) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let blocks = arg_int(cmd, "blocks").unwrap_or(1).clamp(1, 4);
    let lines = with_session(shared, host, player, prefs, |session, _| {
        session.auto.burst_override = u32::try_from(blocks).ok();
        session.invalidate_hud();
        Ok(auto_panel_lines(session, prefs))
    })?;
    send(host, Some(player), lines);
    Ok(blocks)
}

fn place_once(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    if !prefs.auto_place_allow {
        return Err(fail(colored(
            tr0(
                "msg.auto_policy_off",
                "Auto-place is disabled in Options > Mods > Litematica > Auto-place.",
            ),
            RED,
        )));
    }
    let (tick, before) = {
        let mut store = Store::lock(&shared.store);
        let now = store.tick;
        let Some(session) = store.sessions.get_mut(&player.uuid()) else {
            return Err(fail(no_placement()));
        };
        let before = session.auto.placed_total;
        session.auto.pause = None;
        session.auto.pause_item = None;
        (now, before)
    };
    crate::auto_place::run(shared, host, player, tick, true);
    let (after, pause) = {
        let store = Store::lock(&shared.store);
        store.sessions.get(&player.uuid()).map_or((before, None), |s| {
            let item = s
                .auto
                .pause_item
                .as_deref()
                .map(|id| s.items.name_of(id));
            (
                s.auto.placed_total,
                s.auto.pause.map(|p| auto_pause_label(p, item.as_deref())),
            )
        })
    };
    if after > before {
        send(
            host,
            Some(player),
            vec![colored(
                tr1("msg.place_once_done", "Placed %s block (committed with item cost).", s(after - before)),
                GREEN,
            )],
        );
        Ok(1)
    } else {
        let reason = pause.unwrap_or_else(|| auto_pause_label(crate::auto_core::PlacePause::NoCandidate, None));
        send(
            host,
            Some(player),
            vec![
                colored(tr1("msg.place_once_none", "Placed 0 blocks: %s", reason), YELLOW),
                row(vec![
                    run_button(tr0("msg.ctl_at_feet", "[At feet]"), "/schem layer here".into(), GREEN),
                    run_button(tr0("msg.ctl_materials", "[Materials]"), "/schem materials".into(), GOLD),
                    run_button(tr0("msg.ctl_info", "[Panel]"), "/schem".into(), AQUA),
                ]),
            ],
        );
        Ok(0)
    }
}

/// Per-player rate limit for client keybind packets (`None` passes and stamps `now`).
pub fn control_allowed(last: &mut Option<u64>, now: u64) -> bool {
    if last.is_some_and(|prev| now.saturating_sub(prev) < CONTROL_MIN_INTERVAL) {
        return false;
    }
    *last = Some(now);
    true
}

enum ControlOut {
    // `Text` is ~416 B while `Panel` / `PlaceOnce` are small; box the line (`large_enum_variant`).
    Line(Box<Text>),
    Panel(Vec<Text>),
    PlaceOnce(u64),
}

fn ctl_line(text: Text) -> ControlOut {
    ControlOut::Line(Box::new(text))
}

/// Single server entry point for `schem_planner:control` (v2). Closed enum + per-player rate limit;
/// reuses the exact same session mutations as `/schem` and sends one concise status line instead of
/// flooding chat on every key press. `Store` is always dropped before `sync_player`, chat sends and
/// `PlaceOnce`'s host transaction.
#[allow(clippy::too_many_lines)]
pub fn run_control(
    shared: &Arc<Shared>,
    host: &mut dyn ServerHost,
    player: PlayerRef,
    action: ControlAction,
) {
    let Ok(prefs) = guard(shared, host) else {
        return;
    };
    let feet = player_block_pos(host, player);
    let surface = if action == ControlAction::OriginGround {
        ground_surface_y(host, player)
    } else {
        feet[1]
    };
    let uuid = player.uuid();
    let mut sync = false;
    let mut wake = false;
    let mut stopped_mine = None;

    let outcome: Result<ControlOut, Box<Text>> = {
        let mut store = Store::lock(&shared.store);
        let now = store.tick;
        let Some(session) = store.sessions.get_mut(&uuid) else {
            drop(store);
            send(host, Some(player), vec![colored(no_placement(), YELLOW)]);
            return;
        };
        if !control_allowed(&mut session.last_control_tick, now) {
            return;
        }
        let read: &dyn Host = &*host;
        let edited: Result<ControlOut, Box<Text>> = (|| {
            match action {
                ControlAction::OpenPanel => {
                    if session.inv_dirty {
                        session.refresh_carried(read, player);
                    }
                    Ok(ControlOut::Panel(Vec::new()))
                }
                ControlAction::ToggleHolo => {
                    let next = next_holo_mode(session.effective_holo_mode(prefs));
                    session.holo_mode_override = Some(next);
                    sync = true;
                    Ok(ctl_line(tr1(
                        "msg.ctl_holo_short",
                        "[Holo: %s]",
                        holo_mode_label(next),
                    )))
                }
                ControlAction::CycleTint => {
                    let next = next_tint_mode(session.effective_holo_tint(prefs));
                    set_tint(session, Some(next));
                    sync = true;
                    Ok(ctl_line(tr1(
                        "msg.ctl_tint",
                        "[Tint: %s]",
                        tint_mode_label(next),
                    )))
                }
                ControlAction::CycleFrame => {
                    let next = next_frame_mode(session.effective_holo_frame(prefs));
                    set_frame(session, Some(next));
                    sync = true;
                    Ok(ctl_line(tr1(
                        "msg.ctl_frame",
                        "[Frame: %s]",
                        frame_mode_label(next),
                    )))
                }
                ControlAction::ToggleAuto => {
                    if !prefs.auto_place_allow && !session.auto.enabled {
                        return Err(fail(colored(
                            tr0(
                                "msg.auto_policy_off",
                                "Auto-place is disabled in Options > Mods > Litematica > Auto-place.",
                            ),
                            RED,
                        )));
                    }
                    let next = !session.auto.enabled;
                    if next {
                        session.auto.enabled = true;
                        session.auto.pause = None;
                        session.auto.pause_item = None;
                        session.auto.mark_run(now.saturating_sub(20));
                        wake = true;
                    } else {
                        stopped_mine = session.stop_auto();
                    }
                    let state = if next {
                        tr0("msg.state_on", "On")
                    } else {
                        tr0("msg.state_off", "Off")
                    };
                    Ok(ctl_line(tr1("msg.ctl_auto", "[Auto: %s]", state)))
                }
                ControlAction::PlaceOnce => {
                    if !prefs.auto_place_allow {
                        return Err(fail(colored(
                            tr0(
                                "msg.auto_policy_off",
                                "Auto-place is disabled in Options > Mods > Litematica > Auto-place.",
                            ),
                            RED,
                        )));
                    }
                    session.auto.pause = None;
                    session.auto.pause_item = None;
                    Ok(ControlOut::PlaceOnce(now))
                }
                ControlAction::LayerPrev | ControlAction::LayerNext => {
                    let delta = if action == ControlAction::LayerNext { 1 } else { -1 };
                    let step_anchor = current_anchor_y(session, feet[1]);
                    let base = if session.layer_mode == LayerMode::All {
                        LayerMode::Single(step_anchor)
                    } else {
                        session.layer_mode
                    };
                    let y = session.plan.step_layer(step_anchor, delta, prefs.skip_empty_layers);
                    let next = reanchor(base, y);
                    // The step must be visible: with the display pinned to `All` the ghost kept
                    // drawing every storey and Prev/Next looked dead. `/schem layer step` always
                    // left `All`; this button now does too, through the one shared rule.
                    if let Some(mode) = leave_all_for_step(session.effective_holo_mode(prefs)) {
                        session.holo_mode_override = Some(mode);
                    }
                    session.layer_mode = next;
                    session.last_tracked_y = Some(y);
                    session.progress = None;
                    if session.auto.enabled {
                        session.auto.pause = None;
                        session.auto.pause_item = None;
                        session.auto.mark_run(now.saturating_sub(20));
                        wake = true;
                    }
                    sync = true;
                    Ok(ctl_line(tr1(
                        "msg.panel_layer_only",
                        "Layer: %s (see /schem verify)",
                        short_layer_label(next),
                    )))
                }
                ControlAction::LayerAtFeet => {
                    let step_anchor = current_anchor_y(session, feet[1]);
                    let base = if session.layer_mode == LayerMode::All {
                        LayerMode::Single(step_anchor)
                    } else {
                        session.layer_mode
                    };
                    let next = reanchor(base, feet[1]);
                    // Jumping to the player's own layer is a step too, so it also leaves `All`.
                    if let Some(mode) = leave_all_for_step(session.effective_holo_mode(prefs)) {
                        session.holo_mode_override = Some(mode);
                    }
                    session.layer_mode = next;
                    session.last_tracked_y = Some(feet[1]);
                    session.progress = None;
                    if session.auto.enabled {
                        session.auto.pause = None;
                        session.auto.pause_item = None;
                        session.auto.mark_run(now.saturating_sub(20));
                        wake = true;
                    }
                    sync = true;
                    Ok(ctl_line(tr1(
                        "msg.layer_set_short",
                        "Layer: %s",
                        short_layer_label(next),
                    )))
                }
                ControlAction::OriginAtFeet => {
                    set_origin_and_layers(session, read, prefs, feet)?;
                    sync = true;
                    Ok(ctl_line(tr3(
                        "msg.origin_set",
                        "Origin set to %s, %s, %s.",
                        s(feet[0]),
                        s(feet[1]),
                        s(feet[2]),
                    )))
                }
                ControlAction::OriginGround => {
                    let (o, gy) = apply_ground_origin(session, read, prefs, feet, surface, 0)?;
                    sync = true;
                    Ok(ctl_line(tr4(
                        "msg.origin_ground_short",
                        "Ground Y=%s -> origin %s, %s, %s",
                        s(gy),
                        s(o[0]),
                        s(o[1]),
                        s(o[2]),
                    )))
                }
                ControlAction::Rotate90 => {
                    let next = session.placement.rotation.then(Rotation::Clockwise90);
                    session
                        .placement
                        .set_rotation(next)
                        .map_err(|_| fail(out_of_world()))?;
                    session.rebuild(read, prefs.include_fluids);
                    sync = true;
                    let deg = u16::from(next.quarter_turns()) * 90;
                    Ok(ctl_line(tr1("msg.rotated", "Rotation: %s deg.", s(deg))))
                }
                ControlAction::ToggleCompactHud => {
                    let next = !session.effective_hud_compact(prefs);
                    session.hud_compact_override = Some(next);
                    let state = if next {
                        tr0("msg.state_on", "On")
                    } else {
                        tr0("msg.state_off", "Off")
                    };
                    Ok(ctl_line(tr1(
                        "msg.hud_compact_set",
                        "Compact HUD: %s.",
                        state,
                    )))
                }
                ControlAction::ToggleEasyPlace => {
                    if !prefs.easy_place_allow {
                        return Err(easy_policy_error());
                    }
                    let next = !session.effective_easy_place(prefs);
                    session.easy.enabled_override = Some(next);
                    session.easy.notice = None;
                    let (state, _) = replace_state_text(next);
                    sync = true;
                    Ok(ctl_line(tr1("msg.ctl_easy", "[Easy: %s]", state)))
                }
            }
        })();
        match edited {
            Ok(out) => {
                session.invalidate_hud();
                update_hud(host, player, session, prefs, now, true);
                let out = match out {
                    ControlOut::Panel(_) => ControlOut::Panel(unified_panel_lines(session, prefs)),
                    other => other,
                };
                store.mark_saved(uuid, now);
                Ok(out)
            }
            Err(err) => Err(err),
        }
    };
    // `store` guard dropped at block end in every path above.
    if let Some(mine) = stopped_mine {
        crate::auto_place::clear_mining_host(host, player, mine);
    }

    match outcome {
        Err(err) => {
            if wake {
                shared.wake_auto();
            } else {
                shared.mark_hud_dirty();
            }
            if sync {
                shared.holo.sync_player(shared, host, player, prefs, true);
            }
            send(host, Some(player), vec![*err]);
        }
        Ok(ControlOut::Line(line)) => {
            if wake {
                shared.wake_auto();
            } else {
                shared.mark_hud_dirty();
            }
            if sync {
                shared.holo.sync_player(shared, host, player, prefs, true);
            }
            send(host, Some(player), vec![*line]);
        }
        Ok(ControlOut::Panel(lines)) => {
            shared.mark_hud_dirty();
            if sync {
                shared.holo.sync_player(shared, host, player, prefs, true);
            }
            send(host, Some(player), lines);
        }
        Ok(ControlOut::PlaceOnce(tick)) => {
            shared.wake_auto();
            crate::auto_place::run(shared, host, player, tick, true);
            let msg = {
                let store = Store::lock(&shared.store);
                store.sessions.get(&uuid).map_or_else(
                    || s(""),
                    |se| {
                        let item = se
                            .auto
                            .pause_item
                            .as_deref()
                            .map(|id| se.items.name_of(id));
                        match se.auto.pause {
                            Some(p) => colored(
                                tr1(
                                    "msg.place_once_none",
                                    "Placed 0 blocks: %s",
                                    auto_pause_label(p, item.as_deref()),
                                ),
                                YELLOW,
                            ),
                            None => colored(
                                tr1(
                                    "msg.place_once_total",
                                    "Auto placed total: %s",
                                    s(se.auto.placed_total),
                                ),
                                GREEN,
                            ),
                        }
                    },
                )
            };
            send(host, Some(player), vec![msg]);
        }
    }
}

fn verify(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let uuid = player.uuid();
    let py = player_block_pos(host, player)[1];
    let dim = player_dim(host, player);
    let mut store = Store::lock(&shared.store);
    let now = store.tick;
    let Some(session) = store.sessions.get_mut(&uuid) else {
        return Err(fail(no_placement()));
    };
    if dim != session.dimension {
        let line = tr2(
            "msg.verify_wrong_dim",
            "Placement is in %s; you are in %s.",
            s(short_dim(&session.dimension)),
            s(short_dim(&dim)),
        );
        drop(store);
        send(host, Some(player), vec![colored(line, YELLOW)]);
        return Ok(0);
    }
    let y = match session.layer_mode {
        LayerMode::Single(y) => Some(y),
        _ => session.tracked_y(py),
    };
    if let Some(y) = y
        && let Some(level) = player.level(host)
    {
        session.progress = Some(scan_layer(
            host,
            level,
            &session.placement,
            &session.targets,
            y,
        ));
        session.invalidate_hud();
    }
    session.request_holo_full();
    update_hud(host, player, session, prefs, now, true);
    let line = verify_line(session);
    drop(store);
    shared.holo.sync_player(shared, host, player, prefs, true);
    send(host, Some(player), vec![line]);
    Ok(1)
}

pub fn export_extension(raw: Option<&str>) -> Result<&'static str, String> {
    match raw.unwrap_or("json").trim().to_ascii_lowercase().as_str() {
        "json" => Ok("json"),
        "md" | "markdown" => Ok("md"),
        "tsv" => Ok("tsv"),
        other => Err(other.to_string()),
    }
}

fn export(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let ext = export_extension(arg_str(cmd, "format"))
        .map_err(|e| fail(tr1("msg.bad_arg", "Invalid value: %s", s(e))))?;
    let uuid = player.uuid();
    let mut store = Store::lock(&shared.store);
    let Some(session) = store.sessions.get_mut(&uuid) else {
        return Err(fail(no_placement()));
    };
    session.refresh_carried(host, player);
    let scope = session.scope();
    let summary = session.summary(session.effective_sort(prefs));
    let p = &session.placement;
    let meta = PlanMeta {
        file_name: &p.file_name,
        schematic_name: &p.schematic.metadata.name,
        author: &p.schematic.metadata.author,
        format: &session.format_name,
        litematic_version: session.litematic_version,
        data_version: p.schematic.data_version,
        game_data_version: None,
        size: schematic_size(&p.schematic),
        bounds_min: p.bounds().0,
        bounds_max: p.bounds().1,
        origin: p.origin,
        rotation: p.rotation,
        mirror: p.mirror,
        layer_mode: session.layer_mode,
        include_fluids: prefs.include_fluids,
    };
    let names = |id: &str| session.items.name_of(id);
    let body = match ext {
        "json" => plan::export_json(&meta, &scope, &summary, &session.plan, &names),
        "md" => plan::export_markdown(&meta, &scope, &summary, &session.plan, &names),
        _ => plan::export_tsv(&meta, &summary, &names),
    };
    let stem = export_stem(if p.schematic.metadata.name.is_empty() {
        &p.file_name
    } else {
        &p.schematic.metadata.name
    });
    let dir = exports_dir(host);
    let path = dir.join(format!("{stem}.plan.{ext}"));
    let written = fs::create_dir_all(&dir)
        .and_then(|()| fs::write(&path, body.as_bytes()))
        .map_err(|e| format!("{}: {e}", path.display()));
    drop(store);
    match written {
        Ok(()) => {
            let display = path.display().to_string();
            send(
                host,
                Some(player),
                vec![
                    row(vec![
                        colored(
                            tr2(
                                "msg.exported",
                                "Exported %s plan to %s ",
                                s(ext.to_ascii_uppercase()),
                                s(&display),
                            ),
                            GREEN,
                        ),
                        copy_button(tr0("msg.copy_path", "[Copy path]"), &display),
                    ]),
                    summary_footer(&summary),
                ],
            );
            Ok(1)
        }
        Err(e) => Err(fail(tr1("msg.export_failed", "Export failed: %s", s(e)))),
    }
}

fn summary_footer(summary: &GatherSummary) -> Text {
    tr6(
        "msg.export_summary",
        "Plan totals: %s units | carried %s | to gather %s | shulkers %s (left %s) | double chests %s",
        s(summary.total_units),
        s(summary.useful_carried_units),
        s(summary.to_gather_units),
        s(summary.shulker_boxes),
        s(summary.remaining_shulker_boxes),
        s(summary.double_chests),
    )
}

fn restore_failed(file: &str, reason: &str) -> Text {
    tr2(
        "msg.restore_failed",
        "Saved placement '%s' could not be restored: %s",
        s(file),
        s(reason),
    )
}

/// Restores a saved row on login if its file still exists in `config/schematics`.
/// Whether a player who has just joined should be told how to start.
///
/// A new player is dropped into a world with a mod they have never used and no schematic loaded,
/// and the mod says nothing: the sidebar stays empty, the ghost is not there, and the only hint
/// lives inside a panel they have to know to open. This is the one message in the mod that is
/// sent *unprompted*, so it is deliberately narrow: only when nothing is saved for this player,
/// only once per join, and only a hint that is a single tap away from working.
///
/// Kept as a plain predicate so `cargo test` covers it without a host.
pub fn should_welcome(
    has_session: bool,
    has_saved: bool,
    restore_on_join: bool,
    already_said_hello: bool,
) -> bool {
    // A player with a saved schematic is greeted by the restore itself, and a player with a live
    // session in this process is mid-build, not new.
    restore_on_join && !has_session && !has_saved && !already_said_hello
}

pub fn restore_on_join(
    shared: &Arc<Shared>,
    host: &mut dyn ServerHost,
    player: PlayerRef,
    prefs: Prefs,
) -> bool {
    let uuid = player.uuid();
    let mut store = Store::lock(&shared.store);
    store.ensure_saved_loaded(host);
    // The welcome is decided here, where both facts live, but sent after the lock is dropped:
    // chatting while the store is held is what every deadlock in this mod would look like.
    let welcome = should_welcome(
        store.sessions.contains_key(&uuid),
        store.saved.contains_key(&uuid),
        prefs.restore_on_join,
        store.welcomed.contains(&uuid),
    );
    if welcome {
        store.welcomed.insert(uuid);
    }
    drop(store);
    if welcome {
        send_welcome(host, player);
    }
    // Re-locked after the message, and read-only from here: the second lookup only reads.
    let store = Store::lock(&shared.store);
    if !prefs.restore_on_join {
        return false;
    }
    if store.sessions.contains_key(&uuid) {
        return false;
    }
    let Some(saved) = store.saved.get(&uuid).cloned() else {
        return false;
    };
    drop(store);
    let dim_now = player_dim(host, player);
    if dim_now != saved.dimension {
        return false;
    }
    let bytes = match read_schematic_file(&schematics_dir(host), &saved.file_name) {
        Ok(b) => b,
        Err(e) => {
            send(
                host,
                Some(player),
                vec![colored(restore_failed(&saved.file_name, &e), YELLOW)],
            );
            return false;
        }
    };
    let (schem, format) = match formats::load_pure(&bytes, DEFAULT_MAX_UNPACKED) {
        Ok(parsed) => parsed,
        Err(e) => {
            send(
                host,
                Some(player),
                vec![colored(restore_failed(&saved.file_name, &e), YELLOW)],
            );
            return false;
        }
    };
    let litematic_version = if matches!(format, Format::Litematic) {
        schem.version
    } else {
        0
    };
    let Ok(placement) = Placement::placed(
        saved.file_name.clone(),
        schem,
        saved.origin,
        saved.rotation,
        saved.mirror,
    ) else {
        return false;
    };
    let Ok(mut session) = Session::build(
        host,
        placement,
        format.name(),
        litematic_version,
        saved.dimension.clone(),
        saved.layer_mode,
        prefs.include_fluids,
    ) else {
        return false;
    };
    session.source_hash = fnv1a64(&bytes);
    let mut store = Store::lock(&shared.store);
    session.load_id = store.allocate_load_id();
    let now = store.tick;
    update_hud(host, player, &mut session, prefs, now, true);
    let o = session.placement.origin;
    let lines = vec![
        tr5(
            "msg.restored",
            "Restored %s at %s, %s, %s (%s). Tap for controls:",
            s(&saved.file_name),
            s(o[0]),
            s(o[1]),
            s(o[2]),
            layer_label(session.layer_mode),
        ),
        row(vec![
            run_button(tr0("msg.ctl_info", "[Panel]"), "/schem".into(), GOLD),
            run_button(tr0("msg.ctl_nudge", "[Move]"), "/schem origin".into(), AQUA),
            run_button(
                tr0("msg.ctl_materials", "[Materials]"),
                "/schem materials".into(),
                GREEN,
            ),
            run_button(tr0("msg.ctl_unload", "[Unload]"), "/schem unload".into(), RED),
            run_button(tr0("msg.ctl_holo_panel", "[Panel]"), "/schem holo".into(), AQUA),
        ]),
    ];
    store.sessions.insert(uuid, session);
    drop(store);
    shared.holo.sync_player(shared, host, player, prefs, true);
    send(host, Some(player), lines);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use schem_core::plan::OfflineMapping;
    use schem_core::schematic::{BlockState, Metadata, Region, Schematic};

    fn demo_plan() -> plan::PlacementPlan {
        let region = Region::from_fn("r", [0, 0, 0], [1, 3, 1], |[_, y, _]| {
            if y == 1 {
                BlockState::air()
            } else {
                BlockState::new("minecraft:stone", &[])
            }
        });
        let schem = Schematic {
            version: 7,
            data_version: 4671,
            metadata: Metadata::default(),
            regions: vec![region],
        };
        let p = Placement::new("a.litematic".into(), schem, [0, 64, 0]).unwrap();
        plan::PlacementPlan::build(&p, &OfflineMapping, true)
    }

    #[test]
    fn litematica_alias_mirrors_only_schem_usages() {
        assert_eq!(alias_usage("schem").as_deref(), Some("litematica"));
        assert_eq!(
            alias_usage("schem easy [mode:word]").as_deref(),
            Some("litematica easy [mode:word]")
        );
        assert_eq!(
            alias_usage("schem load [file:string] [pos:block_pos]").as_deref(),
            Some("litematica load [file:string] [pos:block_pos]")
        );
        assert_eq!(alias_usage("schematic"), None);
        assert_eq!(alias_usage("schemkeys"), None);
        assert_eq!(alias_usage("other easy"), None);
    }

    #[test]
    fn rotation_and_mirror_args_are_total() {
        assert_eq!(parse_rotation_arg("next", Rotation::Clockwise90), Some(Rotation::Clockwise180));
        assert_eq!(parse_rotation_arg("270", Rotation::None), Some(Rotation::CounterClockwise90));
        assert_eq!(parse_rotation_arg("45", Rotation::None), None);
        assert_eq!(parse_mirror_arg("flip-z"), Some(Mirror::LeftRight));
        assert_eq!(parse_mirror_arg("flip-x"), Some(Mirror::FrontBack));
        assert_eq!(parse_mirror_arg("diagonal"), None);
    }

    #[test]
    fn hud_and_export_args_validate() {
        assert_eq!(parse_hud_arg("actionbar"), Some(Some(2)));
        assert_eq!(parse_hud_arg("both"), Some(Some(3)));
        assert_eq!(parse_hud_arg("default"), Some(None));
        assert_eq!(parse_hud_arg("everywhere"), None);
        assert_eq!(export_extension(None), Ok("json"));
        assert_eq!(export_extension(Some("markdown")), Ok("md"));
        assert!(export_extension(Some("exe")).is_err());
    }

    #[test]
    fn a_new_player_is_told_how_to_start_exactly_once() {
        // Nothing saved, nothing live, never said hello: that is the one case.
        assert!(should_welcome(false, false, true, false));
        // Said already this run: a respawn or a dimension change is not a new player.
        assert!(!should_welcome(false, false, true, true));
        // A saved schematic greets them by restoring itself.
        assert!(!should_welcome(false, true, true, false));
        // A live session is a builder mid-build.
        assert!(!should_welcome(true, false, true, false));
        // The player turned restore-on-join off, so they get no unprompted chat either.
        assert!(!should_welcome(false, false, false, false));
    }

    #[test]
    fn layer_commands_step_only_non_empty_when_asked() {
        let plan = demo_plan(); // non-empty world Y = 64 and 66; Y=65 is empty
        let prefs = Prefs::default();
        assert_eq!(plan.step_layer(64, 1, true), 66);
        assert_eq!(plan.step_layer(64, 1, false), 65);
        let next = resolve_layer_arg("next", LayerMode::Single(64), 64, 64, prefs, &plan).unwrap();
        assert_eq!(next, LayerMode::Single(66));
        let all_to_next = resolve_layer_arg("next", LayerMode::All, 64, 64, prefs, &plan).unwrap();
        assert_eq!(all_to_next, LayerMode::Single(66));
        assert!(resolve_layer_arg("single:nope", LayerMode::All, 64, 64, prefs, &plan).is_err());
    }

    /// Every way of stepping must leave an `All`-pinned display, or the ghost keeps drawing the
    /// whole build and the step looks like nothing happened (the phone report: "every layer
    /// shows"). `layer_step` always did; `/schem layer next|prev` and the Controls buttons did
    /// not, which is the bug this pins.
    #[test]
    fn every_layer_step_leaves_an_all_pinned_display() {
        // The one rule every stepping path consults.
        assert_eq!(leave_all_for_step(HoloMode::All), Some(HoloMode::Layer));
        // A display already showing one layer keeps its choice: no override is forced on it.
        assert_eq!(leave_all_for_step(HoloMode::Layer), None);
        // And a player who turned the ghost off is not overridden into a visible mode.
        assert_eq!(leave_all_for_step(HoloMode::Off), None);
    }

    #[test]
    fn vertical_origin_shift_moves_layer_anchor_without_overflow() {
        assert_eq!(shift_mode_clamped(LayerMode::Single(64), 3), LayerMode::Single(67));
        assert_eq!(
            shift_mode_clamped(LayerMode::Range(10, 20), -15),
            LayerMode::Range(-5, 5)
        );
        assert_eq!(
            shift_mode_clamped(LayerMode::Single(i32::MAX), i64::MAX),
            LayerMode::Single(i32::MAX)
        );
        assert_eq!(
            shift_mode_clamped(LayerMode::Single(i32::MIN), i64::MIN),
            LayerMode::Single(i32::MIN)
        );
        assert_eq!(
            shift_mode_clamped(LayerMode::Above(i32::MAX), i64::MAX),
            LayerMode::Above(i32::MAX)
        );
        assert_eq!(
            shift_mode_clamped(LayerMode::Below(i32::MIN), i64::MIN),
            LayerMode::Below(i32::MIN)
        );
        assert_eq!(
            shift_mode_clamped(LayerMode::Range(-5, 5), i64::MAX),
            LayerMode::Range(i32::MAX, i32::MAX)
        );
        assert_eq!(
            shift_mode_clamped(LayerMode::Range(i32::MIN, i32::MAX), i64::MIN),
            LayerMode::Range(i32::MIN, i32::MIN)
        );
        assert_eq!(
            shift_mode_clamped(LayerMode::All, -999),
            LayerMode::All
        );
    }

    #[test]
    fn hologram_overrides_and_mode_cycle_validate() {
        assert_eq!(resolve_alpha_override(None), Ok(None));
        assert_eq!(resolve_alpha_override(Some(0)), Ok(None));
        assert_eq!(resolve_alpha_override(Some(12)), Ok(Some(12)));
        assert_eq!(resolve_alpha_override(Some(95)), Ok(Some(95)));
        assert!(resolve_alpha_override(Some(5)).is_err());
        assert!(resolve_alpha_override(Some(-1)).is_err());
        assert_eq!(resolve_radius_override(Some(0)), Ok(None));
        assert_eq!(resolve_radius_override(Some(16)), Ok(Some(16)));
        assert_eq!(resolve_radius_override(Some(256)), Ok(Some(256)));
        assert!(resolve_radius_override(Some(8)).is_err());
        assert_eq!(resolve_holo_mode("toggle", HoloMode::Layer), Some(Some(HoloMode::All)));
        assert_eq!(resolve_holo_mode("cycle", HoloMode::Off), Some(Some(HoloMode::Layer)));
        assert_eq!(resolve_holo_mode("default", HoloMode::All), Some(None));
        assert_eq!(resolve_holo_mode("off", HoloMode::All), Some(Some(HoloMode::Off)));
        assert_eq!(resolve_holo_mode("placed", HoloMode::All), None);
    }

    #[test]
    fn feet_relative_y_and_here_ignore_stale_layer_anchors() {
        assert_eq!(parse_rel_y("~", -59), Some(-59));
        assert_eq!(parse_rel_y("~+2", -59), Some(-57));
        assert_eq!(parse_rel_y("~2", -59), Some(-57));
        assert_eq!(parse_rel_y("~-3", -59), Some(-62));
        assert_eq!(parse_rel_y("-60", -59), Some(-60));
        assert_eq!(parse_rel_y("~+-1", -59), None);
        assert_eq!(parse_rel_y("~+10", i32::MAX - 5), None);
        assert_eq!(parse_rel_y("~-10", i32::MIN + 5), None);

        let plan = demo_plan();
        let prefs = Prefs::default();
        // Previously selected Y=64 must NOT pin `here`, `single` or `~` when feet are at Y=70.
        for arg in ["here", "~", "single"] {
            let got = resolve_layer_arg(arg, LayerMode::Single(64), 64, 70, prefs, &plan).unwrap();
            assert_eq!(got, LayerMode::Single(70), "{arg}");
        }
        assert_eq!(
            resolve_layer_arg("~+2", LayerMode::Single(64), 64, -60, prefs, &plan),
            Ok(LayerMode::Single(-58))
        );
        assert_eq!(
            resolve_layer_arg("~-1", LayerMode::All, 64, -60, prefs, &plan),
            Ok(LayerMode::Single(-61))
        );
        assert_eq!(
            resolve_layer_arg("-60", LayerMode::All, 64, 70, prefs, &plan),
            Ok(LayerMode::Single(-60))
        );
        assert_eq!(
            resolve_layer_arg("single:~+1", LayerMode::All, 64, -60, prefs, &plan),
            Ok(LayerMode::Single(-59))
        );
        assert_eq!(
            resolve_layer_arg("above:~-2", LayerMode::All, 64, -60, prefs, &plan),
            Ok(LayerMode::Above(-62))
        );
        assert_eq!(
            resolve_layer_arg("range:~-1..~+2", LayerMode::All, 64, -60, prefs, &plan),
            Ok(LayerMode::Range(-61, -58))
        );
        assert_eq!(
            resolve_layer_arg("above", LayerMode::Single(64), 64, 70, prefs, &plan),
            Ok(LayerMode::Above(70))
        );
        assert!(resolve_layer_arg("~+nope", LayerMode::All, 64, 70, prefs, &plan).is_err());
    }

    #[test]
    fn tint_frame_and_control_rate_limit_validate() {
        assert_eq!(
            resolve_tint_override(None, TintMode::Models),
            Ok(Some(TintMode::Balanced))
        );
        assert_eq!(
            resolve_tint_override(Some("full"), TintMode::Models),
            Ok(Some(TintMode::Full))
        );
        assert_eq!(resolve_tint_override(Some("default"), TintMode::Full), Ok(None));
        assert!(resolve_tint_override(Some("blue"), TintMode::Full).is_err());
        assert_eq!(
            resolve_frame_override(None, FrameMode::Off),
            Ok(Some(FrameMode::Layer))
        );
        assert_eq!(
            resolve_frame_override(Some("box"), FrameMode::Layer),
            Ok(Some(FrameMode::Box))
        );
        assert_eq!(
            resolve_frame_override(Some("ring"), FrameMode::Box),
            Ok(Some(FrameMode::Layer))
        );
        let mut last = None;
        assert!(control_allowed(&mut last, 0), "first key press at tick 0 passes");
        assert!(!control_allowed(&mut last, 1));
        assert!(control_allowed(&mut last, 2));
        assert!(!control_allowed(&mut last, 3));
        assert!(control_allowed(&mut last, 10));
    }

    #[test]
    fn wide_translation_helpers_keep_argument_order() {
        use crate::text::tr8;
        let _ = tr8("k", "%s %s %s %s %s %s %s %s", s(1), s(2), s(3), s(4), s(5), s(6), s(7), s(8));
        let _ = tr9("k", "%s%s%s%s%s%s%s%s%s", s(1), s(2), s(3), s(4), s(5), s(6), s(7), s(8), s(9));
    }
}

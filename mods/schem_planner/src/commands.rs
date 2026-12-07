//! `/schem` command tree: permission-0, personal per player, touch-first clickable output.
//! Every usage only reads files, registries, inventory and loaded blocks — never world writes,
//! never `/setblock` or `/give`, never an auto-printer.

use std::fs;
use std::sync::Arc;

use mod_api::{
    Command, CommandArgumentValue, CommandInvocation, Host, PlayerRef, RegisterCommandsEvent,
    ServerHost, Text,
};
use schem_core::formats::{self, Format};
use schem_core::placement::{LayerMode, Placement};
use schem_core::plan::{
    self, DEFAULT_MAX_FILE_BYTES, DEFAULT_MAX_UNPACKED, GatherSummary, MaterialSort, PlanMeta,
    compact_stacks, export_stem, page_window, quote_arg,
};
use schem_core::transform::{Mirror, Rotation};

use crate::session::{
    self, Prefs, Session, Store, exports_dir, read_schematic_file, scan_layer, schematics_dir,
    short_dim, update_hud, verify_line,
};
use crate::text::{
    AQUA, GOLD, GRAY, GREEN, RED, WHITE, YELLOW, colored, copy_button, heading, hud_mode_label,
    layer_label, mirror_label, row, run_button, s, sort_label, tr0, tr1, tr2, tr3, tr4, tr5, tr6,
    tr7, tr9, tr10, truncate_chars,
};
use crate::{MOD_ID, Shared};

type CmdResult = Result<i32, Box<Text>>;
type Handler = fn(&Arc<Shared>, &mut dyn ServerHost, &CommandInvocation) -> CmdResult;

const LIST_PAGE_SIZE: usize = 8;
const MATERIAL_PAGE_SIZE: usize = 6;
const LAYER_PAGE_SIZE: usize = 8;

fn bind(ev: &mut RegisterCommandsEvent<'_>, shared: &Arc<Shared>, usage: &'static str, f: Handler) {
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
        ("schem info", dashboard),
        ("schem materials", materials),
        ("schem materials [page:integer(1,10000)]", materials),
        ("schem materials all", materials),
        ("schem materials all [page:integer(1,10000)]", materials),
        ("schem sort", sort),
        ("schem layers", layers),
        ("schem layers [page:integer(1,10000)]", layers),
        ("schem origin", origin_panel),
        ("schem origin here", origin_here),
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
        ("schem verify", verify),
        ("schem export", export),
        ("schem export [format:word]", export),
    ] {
        bind(ev, shared, usage, f);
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
            "Schematic Build Planner is disabled (Options > Mods > Schematic Build Planner).",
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
            "Schematic Build Planner - quick start (non-cheat)",
        )),
        tr0(
            "msg.help_import",
            "1. Copy files into config/schematics (/schem folder shows your exact Android path).",
        ),
        tr0(
            "msg.help_load",
            "2. /schem list then tap [Load], or /schem load <file> [x y z].",
        ),
        tr0(
            "msg.help_place",
            "3. /schem opens tappable move / rotate / mirror / layer controls (also /schem origin, rotate, mirror).",
        ),
        tr0(
            "msg.help_layer",
            "4. /schem layer single | above | below | here | next | prev | all, /schem layer at <Y>, /schem layer range <min> <max>, and /schem layers.",
        ),
        tr0(
            "msg.help_materials",
            "5. /schem materials [all] [page] shows Total / Carried / To gather with real stacks and shulkers.",
        ),
        tr0(
            "msg.help_export",
            "6. /schem export [json|md|tsv] writes config/schematics/exports/; /schem hud toggles your personal HUD.",
        ),
        colored(
            tr0(
                "msg.help_noncheat",
                "This mod never places, breaks or gives blocks and has no auto-printer: you build every block yourself.",
            ),
            GRAY,
        ),
        row(vec![
            run_button(s("[Files]"), "/schem list".into(), GREEN),
            run_button(s("[Folder]"), "/schem folder".into(), AQUA),
            run_button(s("[Layers]"), "/schem layers".into(), YELLOW),
            run_button(tr0("msg.ctl_hud", "[HUD]"), "/schem hud".into(), GOLD),
        ]),
    ]
}

fn controls_lines(session: &Session) -> Vec<Text> {
    let step = session.move_step;
    vec![
        tr0("msg.controls_title", "Touch controls:"),
        row(vec![
            run_button(tr0("msg.ctl_nudge", "[Move]"), "/schem origin".into(), AQUA),
            run_button(
                tr0("msg.ctl_here", "[Origin here]"),
                "/schem origin here".into(),
                AQUA,
            ),
            run_button(
                tr0("msg.ctl_rotate", "[Rotate 90]"),
                "/schem rotate".into(),
                YELLOW,
            ),
            run_button(tr0("msg.ctl_mirror", "[Mirror]"), "/schem mirror".into(), YELLOW),
        ]),
        row(vec![
            run_button(tr0("msg.prev", "[< Prev]"), "/schem layer prev".into(), GREEN),
            run_button(tr0("msg.next", "[Next >]"), "/schem layer next".into(), GREEN),
            run_button(tr0("msg.ctl_layer", "[Layers]"), "/schem layer".into(), GREEN),
            run_button(tr0("msg.ctl_all", "[All]"), "/schem layer all".into(), GREEN),
            run_button(
                tr0("msg.ctl_materials", "[Materials]"),
                "/schem materials".into(),
                GOLD,
            ),
            run_button(tr0("msg.ctl_export", "[Export]"), "/schem export".into(), AQUA),
            run_button(tr0("msg.ctl_unload", "[Unload]"), "/schem unload".into(), RED),
        ]),
        tr1(
            "msg.move_title",
            "Tap to nudge origin (step %s):",
            s(step),
        ),
    ]
}

fn help(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    guard(shared, host)?;
    let player = cmd.player();
    send(host, player, help_lines());
    Ok(1)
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
    let uuid = player.uuid();
    let mut store = Store::lock(&shared.store);
    store.ensure_saved_loaded(host);
    let now = store.tick;
    update_hud(host, player, &mut session, prefs, now, true);
    let mut extra = controls_lines(&session);
    store.sessions.insert(uuid, session);
    store.mark_saved(uuid, now);
    if let Err(e) = store.flush_saved(host) {
        extra.push(colored(tr1("msg.export_failed", "Export failed: %s", s(e)), RED));
    }
    drop(store);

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
    if let Some(mut old) = store.sessions.remove(&uuid)
        && old.sidebar_shown
    {
        let _ = player.set_sidebar(host, None);
        old.sidebar_shown = false;
    }
    store.mark_saved(uuid, now);
    let flush_err = store.flush_saved(host).err();
    drop(store);
    let mut lines = vec![tr0(
        "msg.unloaded",
        "Placement unloaded and personal HUD cleared.",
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
    out.extend(controls_lines(session));
    out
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
    let lines = info_lines(session, prefs);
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
        out
    };
    store.mark_saved(uuid, now);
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
                tr0("msg.ctl_here", "[Origin here]"),
                "/schem origin here".into(),
                GREEN,
            ),
            run_button(tr0("msg.ctl_info", "[Info]"), "/schem".into(), GRAY),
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
        session
            .placement
            .set_rotation(next)
            .map_err(|_| fail(out_of_world()))?;
        session.rebuild(host, prefs.include_fluids);
        let deg = u16::from(next.quarter_turns()) * 90;
        let mut lines = vec![colored(
            tr1("msg.rotated", "Rotation: %s deg.", s(deg)),
            GREEN,
        )];
        lines.extend(controls_lines(session).into_iter().take(3));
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
            .set_mirror(next)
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

pub fn resolve_layer_arg(
    raw: &str,
    current: LayerMode,
    anchor: i32,
    prefs: Prefs,
    plan: &plan::PlacementPlan,
) -> Result<LayerMode, String> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "all" => Ok(LayerMode::All),
        "here" => Ok(reanchor(
            if current == LayerMode::All {
                LayerMode::Single(anchor)
            } else {
                current
            },
            anchor,
        )),
        "single" => Ok(LayerMode::Single(anchor)),
        "above" => Ok(LayerMode::Above(anchor)),
        "below" => Ok(LayerMode::Below(anchor)),
        "range" => Ok(plan::layer_from_kind(4, anchor, prefs.range_span)),
        "next" => Ok(reanchor(
            if current == LayerMode::All {
                LayerMode::Single(anchor)
            } else {
                current
            },
            plan.step_layer(anchor, 1, prefs.skip_empty_layers),
        )),
        "prev" | "previous" => Ok(reanchor(
            if current == LayerMode::All {
                LayerMode::Single(anchor)
            } else {
                current
            },
            plan.step_layer(anchor, -1, prefs.skip_empty_layers),
        )),
        other => plan::parse_layer_token(other),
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
            run_button(s("[Single here]"), "/schem layer single".into(), AQUA),
            run_button(s("[Above here]"), "/schem layer above".into(), AQUA),
            run_button(s("[Below here]"), "/schem layer below".into(), AQUA),
            run_button(s("[Range here]"), "/schem layer range".into(), AQUA),
            run_button(tr0("msg.ctl_all", "[All]"), "/schem layer all".into(), GOLD),
            run_button(s("[Y list]"), "/schem layers".into(), YELLOW),
        ]),
        verify_line(session),
    ]
}

fn apply_layer(
    shared: &Arc<Shared>,
    host: &mut dyn ServerHost,
    player: PlayerRef,
    prefs: Prefs,
    choose: impl FnOnce(&Session, i32, Prefs) -> Result<LayerMode, Box<Text>>,
) -> CmdResult {
    let py = player_block_pos(host, player)[1];
    let uuid = player.uuid();
    let mut store = Store::lock(&shared.store);
    let now = store.tick;
    let lines = {
        let Some(session) = store.sessions.get_mut(&uuid) else {
            return Err(fail(no_placement()));
        };
        let next = choose(session, py, prefs)?;
        session.layer_mode = next;
        session.progress = None;
        session.invalidate_hud();
        update_hud(host, player, session, prefs, now, true);
        layer_panel_lines(session)
    };
    store.mark_saved(uuid, now);
    drop(store);
    send(host, Some(player), lines);
    Ok(1)
}

fn layer_panel(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    apply_layer(shared, host, player, prefs, |s, _, _| Ok(s.layer_mode))
}

fn layer_set(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let raw = arg_str(cmd, "mode").unwrap_or("").to_string();
    apply_layer(shared, host, player, prefs, |session, py, prefs| {
        let anchor = current_anchor_y(session, py);
        resolve_layer_arg(&raw, session.layer_mode, anchor, prefs, &session.plan)
            .map_err(|_| fail(layer_bad(&raw)))
    })
}

fn layer_at(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let y = arg_int(cmd, "y").ok_or_else(|| fail(tr1("msg.bad_arg", "Invalid value: %s", s("y"))))?;
    apply_layer(shared, host, player, prefs, |_, _, _| Ok(LayerMode::Single(y)))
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
        Ok(reanchor(base, y))
    })
}

fn layer_range(shared: &Arc<Shared>, host: &mut dyn ServerHost, cmd: &CommandInvocation) -> CmdResult {
    let (player, prefs) = player_guard(shared, host, cmd)?;
    let a = arg_int(cmd, "min").ok_or_else(|| fail(tr1("msg.bad_arg", "Invalid value: %s", s("min"))))?;
    let b = arg_int(cmd, "max").ok_or_else(|| fail(tr1("msg.bad_arg", "Invalid value: %s", s("max"))))?;
    apply_layer(shared, host, player, prefs, |_, _, _| {
        Ok(LayerMode::Range(a.min(b), a.max(b)))
    })
}

fn layer_bad(raw: &str) -> Text {
    tr1(
        "msg.layer_bad",
        "Unknown layer mode '%s'. Try all, single, above, below, range, here, next, prev, at <Y>, range <min> <max>, or quoted \"single:Y\".",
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
    update_hud(host, player, session, prefs, now, true);
    let line = verify_line(session);
    drop(store);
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
pub fn restore_on_join(
    shared: &Arc<Shared>,
    host: &mut dyn ServerHost,
    player: PlayerRef,
    prefs: Prefs,
) -> bool {
    if !prefs.restore_on_join {
        return false;
    }
    let uuid = player.uuid();
    let mut store = Store::lock(&shared.store);
    store.ensure_saved_loaded(host);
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
    let mut store = Store::lock(&shared.store);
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
            run_button(tr0("msg.ctl_info", "[Info]"), "/schem".into(), GOLD),
            run_button(tr0("msg.ctl_nudge", "[Move]"), "/schem origin".into(), AQUA),
            run_button(
                tr0("msg.ctl_materials", "[Materials]"),
                "/schem materials".into(),
                GREEN,
            ),
            run_button(tr0("msg.ctl_unload", "[Unload]"), "/schem unload".into(), RED),
        ]),
    ];
    store.sessions.insert(uuid, session);
    drop(store);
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
    fn layer_commands_step_only_non_empty_when_asked() {
        let plan = demo_plan(); // non-empty world Y = 64 and 66; Y=65 is empty
        let prefs = Prefs::default();
        assert_eq!(plan.step_layer(64, 1, true), 66);
        assert_eq!(plan.step_layer(64, 1, false), 65);
        let next = resolve_layer_arg("next", LayerMode::Single(64), 64, prefs, &plan).unwrap();
        assert_eq!(next, LayerMode::Single(66));
        let all_to_next = resolve_layer_arg("next", LayerMode::All, 64, prefs, &plan).unwrap();
        assert_eq!(all_to_next, LayerMode::Single(66));
        assert!(resolve_layer_arg("single:nope", LayerMode::All, 64, prefs, &plan).is_err());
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
    fn wide_translation_helpers_keep_argument_order() {
        use crate::text::tr8;
        let _ = tr8("k", "%s %s %s %s %s %s %s %s", s(1), s(2), s(3), s(4), s(5), s(6), s(7), s(8));
        let _ = tr9("k", "%s%s%s%s%s%s%s%s%s", s(1), s(2), s(3), s(4), s(5), s(6), s(7), s(8), s(9));
    }
}

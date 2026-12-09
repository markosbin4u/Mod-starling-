//! Atlas Map — a phone-first minimap for Starling Preview (Sunrise 26.3).
//!
//! Client-only drawing: the mod reads blocks the client already holds, paints a round map into
//! its own small dynamic texture, and draws waypoints and nearby players/mobs on the HUD. Every
//! world read is budgeted so a rebuild can never stall a phone frame, and nothing is ever
//! written back to the world.

// `deny` (not `forbid`): Starling's prebuilt entry app appends `#[unsafe(no_mangle)]` exports
// with a module-local override, which `forbid` would reject before compiling.
#![deny(unsafe_code)]

mod colors;
mod hud;
mod map_core;
mod sampler;
mod shade;
mod screen;
mod text;
mod waypoints;

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use mod_api::{
    self, ClientBlockChangedEvent, ClientHost, ClientLevelLoadEvent, ClientLevelUnloadEvent,
    ClientSetupContext, ClientSetupEvent, ClientTickPreEvent, Command, Host, Hooks,
    KeyConflictContext, KeyRegistration, ModKeyMappingRef, Registrar, RegistrationContext,
    MouseButtonPostEvent, RegisterClientCommandsEvent, RenderGuiPostEvent, ScreenInitPostEvent,
    ScreenRenderPostEvent,
    SettingKey, SettingSpec, SubmitCustomGeometryEvent, Text, WorldDepth, WorldLine,
};

use crate::text::{tr0, tr1};
use map_core::MapPrefs;
use sampler::Painter;

pub const MOD_ID: &str = "atlas_map";
const CAT_MAP: &str = "atlas_map.settings.category";
const CAT_KEYS: &str = "atlas_map.keys.category";
/// The waypoint + level book: one file for this installation, one list per dimension.
const BOOK: &str = "book";
/// Key mapping ids registered on Options > Controls.
const KEY_GUI: &str = "open_gui";
const KEY_TOGGLE: &str = "toggle_map";
const KEY_ZOOM_IN: &str = "zoom_in";
const KEY_ZOOM_OUT: &str = "zoom_out";

/// Player-facing switches, read live from the mod's settings page.
#[derive(Default)]
struct Settings {
    enabled: OnceLock<SettingKey>,
    corner: OnceLock<SettingKey>,
    cave_mode: OnceLock<SettingKey>,
    radar: OnceLock<SettingKey>,
    waypoint_beams: OnceLock<SettingKey>,
    show_names: OnceLock<SettingKey>,
    zoom: OnceLock<SettingKey>,
    hillshade: OnceLock<SettingKey>,
}

fn remember(slot: &OnceLock<SettingKey>, registered: Result<SettingKey, mod_api::SettingError>) {
    if let Ok(key) = registered {
        let _ = slot.set(key);
    }
}

fn flag(host: &dyn Host, slot: &OnceLock<SettingKey>, default: bool) -> bool {
    slot.get()
        .and_then(|&key| host.setting_bool(key).ok())
        .unwrap_or(default)
}

fn choice(host: &dyn Host, slot: &OnceLock<SettingKey>, default: u32) -> u32 {
    slot.get()
        .and_then(|&key| host.setting_choice(key).ok())
        .unwrap_or(default)
}

/// Everything the map keeps between frames. One lock, so the HUD, the tick and the waypoint
/// screen never see a half-finished edit.
pub(crate) struct Core {
    painter: Painter,
    book: waypoints::Book,
    book_path: PathBuf,
    /// The dimension the screen and the map are working in.
    dimension: String,
    /// Bumped whenever a new client level installs, so the texture never mixes worlds.
    serial: u64,
    tick: u64,
    last_scan_tick: u64,
    /// The slice the player pinned from the screen, `None` for the automatic slice.
    preset: Option<i32>,
    /// Block changes waiting for a cheap patch repaint.
    edits: Vec<[i32; 3]>,
    /// Controls handles, resolved lazily because they arrive with the client.
    gui_key: Option<ModKeyMappingRef>,
    toggle_key: Option<ModKeyMappingRef>,
    zoom_in_key: Option<ModKeyMappingRef>,
    zoom_out_key: Option<ModKeyMappingRef>,
    /// The `enabled` switch, for the screen's own on/off button.
    map_key: Option<SettingKey>,
    /// This tick's switches, so a command executor (which owns no `&Mod`) reads the same view.
    prefs: MapPrefs,
    /// The zoom step, `0..ZOOMS.len()`.
    zoom: usize,
    /// The HUD's geometry for the frame just drawn, so a press knows what it hit.
    hud: Option<hud::Frame>,
}

impl Default for Core {
    fn default() -> Self {
        Self {
            painter: Painter::default(),
            book: waypoints::Book::default(),
            book_path: PathBuf::new(),
            dimension: "minecraft:overworld".to_string(),
            serial: 0,
            tick: 0,
            last_scan_tick: 0,
            preset: None,
            edits: Vec::new(),
            gui_key: None,
            toggle_key: None,
            zoom_in_key: None,
            zoom_out_key: None,
            map_key: None,
            prefs: MapPrefs::default(),
            zoom: map_core::DEFAULT_ZOOM,
            hud: None,
        }
    }
}

/// Draft and selection state of the waypoint screen.
#[derive(Default)]
pub(crate) struct Draft {
    name: String,
    /// The selected row, by its stable key, so inserting a point never moves the selection.
    selected: Option<screen::Key>,
    scroll: usize,
    status: screen::Status,
}

#[derive(Default)]
struct Mod {
    settings: Settings,
    core: Arc<Mutex<Core>>,
    draft: Arc<Mutex<Draft>>,
}

pub(crate) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Mod {
    fn prefs(&self, host: &dyn Host) -> MapPrefs {
        let d = MapPrefs::default();
        MapPrefs {
            enabled: flag(host, &self.settings.enabled, d.enabled),
            corner: choice(host, &self.settings.corner, d.corner),
            cave_mode: flag(host, &self.settings.cave_mode, d.cave_mode),
            radar: flag(host, &self.settings.radar, d.radar),
            waypoint_beams: flag(host, &self.settings.waypoint_beams, d.waypoint_beams),
            show_names: flag(host, &self.settings.show_names, d.show_names),
            hillshade: flag(host, &self.settings.hillshade, d.hillshade),
        }
    }

    /// Save the book, telling the player if the disk refused.
    fn persist(host: &mut dyn ClientHost, core: &Core) -> bool {
        if waypoints::save(&core.book_path, &core.book) {
            return true;
        }
        let _ = host.set_overlay_message(
            tr0("msg.save_failed", "Could not save the waypoint file."),
            false,
        );
        false
    }

    /// Add (or replace) a waypoint at the player's feet.
    // A localized `Text` is ~400 bytes by construction, and the message goes straight to the
    // action bar and chat, so boxing it would only unwrap again at every call site.
    #[allow(clippy::result_large_err)]
    fn add_here(
        host: &mut dyn ClientHost,
        core: &mut Core,
        name: &str,
    ) -> Result<String, Text> {
        let Some(player) = host.local_player() else {
            return Err(tr0("msg.no_world", "Join a world first."));
        };
        let Some(pos) = player.entity().position(host) else {
            return Err(tr0("msg.no_world", "Join a world first."));
        };
        let Some(clean) = waypoints::clean_name(name) else {
            return Err(tr1(
                "msg.bad_name",
                "Write a name of 1–24 letters first.",
                text::s(waypoints::MAX_NAME),
            ));
        };
        let wp = waypoints::Waypoint {
            x: pos[0].floor() as i32,
            y: pos[1].floor() as i32,
            z: pos[2].floor() as i32,
            name: clean.clone(),
            argb: 0xFF3388FF,
        };
        if !core.book.insert(&core.dimension, wp) {
            return Err(tr0("msg.full", "The waypoint list is full."));
        }
        let _ = Self::persist(host, core);
        Ok(clean)
    }

    /// Save the player's current Y level under `label`.
    #[allow(clippy::result_large_err)]
    fn save_level(
        host: &mut dyn ClientHost,
        core: &mut Core,
        label: &str,
    ) -> Result<i32, Text> {
        let Some(player) = host.local_player() else {
            return Err(tr0("msg.no_world", "Join a world first."));
        };
        let Some(pos) = player.entity().position(host) else {
            return Err(tr0("msg.no_world", "Join a world first."));
        };
        let y = pos[1].floor() as i32;
        let label = waypoints::clean_name(label).unwrap_or_else(|| format!("Y {y}"));
        if !core.book.save_level(&core.dimension, &label, y) {
            return Err(tr0("msg.levels_full", "The saved-level list is full."));
        }
        let _ = Self::persist(host, core);
        Ok(y)
    }

    /// Delete the selected row (a waypoint, or a saved Y level).
    #[allow(clippy::result_large_err)]
    fn delete_selected(
        host: &mut dyn ClientHost,
        core: &mut Core,
        key: Option<screen::Key>,
    ) -> Result<(), Text> {
        let removed = match key {
            Some(screen::Key::Point(name)) => core.book.remove(&core.dimension, &name),
            Some(screen::Key::Level(y)) => {
                if core.preset == Some(y) {
                    core.preset = None;
                }
                core.book.remove_level(&core.dimension, y)
            }
            None => return Err(tr0("msg.nothing_selected", "Tap a row first.")),
        };
        if removed {
            let _ = Self::persist(host, core);
            Ok(())
        } else {
            Err(tr0("msg.nothing_selected", "Tap a row first."))
        }
    }

    /// Step the pinned slice: auto → each saved Y → auto.
    fn cycle_slice(core: &mut Core) -> Option<i32> {
        let levels = core.book.levels(&core.dimension).to_vec();
        if levels.is_empty() {
            core.preset = None;
            return None;
        }
        core.preset = match core.preset {
            None => Some(levels[0].1),
            Some(current) => {
                let slot = levels
                    .iter()
                    .position(|(_, y)| *y == current)
                    .map(|index| index + 1);
                slot.and_then(|index| levels.get(index)).map(|(_, y)| *y)
            }
        };
        core.preset
    }

    /// Step the zoom, telling the player where it landed.
    fn zoom_by(
        host: &mut dyn ClientHost,
        core: &mut Core,
        key: Option<SettingKey>,
        delta: i32,
    ) -> Option<i32> {
        let next = map_core::zoom_step(core.zoom, delta);
        core.zoom = next;
        if let Some(key) = key {
            let _ = host.set_setting(key, mod_api::SettingValue::Choice(next));
        }
        let line = tr1(
            "msg.zoom",
            "Map zoom: %s blocks a pixel",
            text::s(map_core::ZOOMS[next]),
        );
        let _ = host.set_overlay_message(line, true);
        Some(1)
    }

    fn open_gui(host: &mut dyn ClientHost) -> Option<i32> {
        Some(i32::from(host.mod_screen_open(MOD_ID)))
    }

    /// Toggle the map switch; `Some` when the setting is known.
    fn toggle_map(host: &mut dyn ClientHost, key: Option<SettingKey>) -> Option<i32> {
        let key = key?;
        let on = host.setting_bool(key).unwrap_or(true);
        let _ = host.set_setting(key, mod_api::SettingValue::Toggle(!on));
        let line = if on {
            tr0("msg.map_off", "Atlas Map: off")
        } else {
            tr0("msg.map_on", "Atlas Map: on")
        };
        let _ = host.set_overlay_message(line, true);
        Some(1)
    }

    /// Pin slice `y`, or clear the pin with `None`.
    fn pin_slice(host: &mut dyn ClientHost, core: &mut Core, preset: Option<i32>) -> Option<i32> {
        core.preset = preset;
        let line = match preset {
            Some(y) => tr1("msg.slice_pinned", "Slice: Y %s", text::s(y)),
            None => tr0("msg.slice_auto", "Slice: automatic"),
        };
        let _ = host.set_overlay_message(line, true);
        Some(1)
    }

    /// Cycle the auto → saved Y → auto pin, telling the player where it landed.
    fn cycle(host: &mut dyn ClientHost, core: &mut Core) -> Option<i32> {
        let preset = Self::cycle_slice(core);
        let line = match preset {
            Some(y) => tr1("msg.slice_pinned", "Slice: Y %s", text::s(y)),
            None => tr0("msg.slice_auto", "Slice: automatic"),
        };
        let _ = host.set_overlay_message(line, true);
        Some(1)
    }
}

/// The `/atlas` status sheet: one tagged line, kept current, with a tappable on/off button.
fn status_sheet(host: &mut dyn ClientHost, core: &Core) -> Option<i32> {
    let prefs = core.prefs;
    let slice = match core.preset {
        Some(y) => tr1("msg.slice_pinned", "Slice: Y %s", text::s(y)),
        None if prefs.cave_mode => tr0("msg.slice_feet", "Slice: at your feet"),
        None => tr0("msg.slice_surface", "Slice: surface"),
    };
    let zoom = map_core::ZOOMS[core.zoom.min(map_core::ZOOMS.len() - 1)];
    let state = if prefs.enabled {
        tr0("msg.on", "on")
    } else {
        tr0("msg.off", "off")
    };
    let line = text::tr(
        "msg.status",
        "Atlas Map — %s, %s, %s blocks a pixel",
        vec![state, slice, text::s(zoom)],
    );
    let toggle = if prefs.enabled {
        text::run_button(tr0("msg.btn_off", "[Off]"), "/atlas off".to_string(), text::RED)
    } else {
        text::run_button(tr0("msg.btn_on", "[On]"), "/atlas on".to_string(), text::GREEN)
    };
    // Two stable tags: `chat_line_tagged` replaces a line in place, so a repeated `/atlas`
    // refreshes instead of stacking a new sheet into chat every time.
    let _ = host.chat_line_tagged("atlas_map:status", line);
    let sheet = text::colored(
        text::tr(
            "msg.status_help",
            "[W] Waypoints   [S] Slice   %s",
            vec![toggle],
        ),
        text::GOLD,
    );
    let _ = host.chat_line_tagged("atlas_map:help", sheet);
    Some(1)
}

#[mod_api::sunrise_mod]
impl Hooks for Mod {
    fn register(&self, registrar: &mut dyn Registrar, _: &RegistrationContext) {
        let d = MapPrefs::default();

        for (slot, key, label, tip, default) in [
            (
                &self.settings.enabled,
                "enabled",
                "atlas_map.settings.enabled",
                Some("atlas_map.settings.enabled.tooltip"),
                d.enabled,
            ),
            (
                &self.settings.cave_mode,
                "cave_mode",
                "atlas_map.settings.cave_mode",
                Some("atlas_map.settings.cave_mode.tooltip"),
                d.cave_mode,
            ),
            (
                &self.settings.radar,
                "radar",
                "atlas_map.settings.radar",
                Some("atlas_map.settings.radar.tooltip"),
                d.radar,
            ),
            (
                &self.settings.waypoint_beams,
                "waypoint_beams",
                "atlas_map.settings.waypoint_beams",
                Some("atlas_map.settings.waypoint_beams.tooltip"),
                d.waypoint_beams,
            ),
            (
                &self.settings.show_names,
                "show_names",
                "atlas_map.settings.show_names",
                Some("atlas_map.settings.show_names.tooltip"),
                d.show_names,
            ),
            (
                &self.settings.hillshade,
                "hillshade",
                "atlas_map.settings.hillshade",
                Some("atlas_map.settings.hillshade.tooltip"),
                d.hillshade,
            ),
        ] {
            let mut spec = SettingSpec::toggle(key, label, default);
            if let Some(tip) = tip {
                spec = spec.tooltip(tip);
            }
            remember(slot, registrar.register_setting(spec));
            let _ = registrar.categorize_setting(key, CAT_MAP);
        }

        remember(
            &self.settings.zoom,
            registrar.register_setting(
                SettingSpec::choice(
                    "zoom",
                    "atlas_map.settings.zoom",
                    [
                        "atlas_map.settings.zoom.0",
                        "atlas_map.settings.zoom.1",
                        "atlas_map.settings.zoom.2",
                        "atlas_map.settings.zoom.3",
                        "atlas_map.settings.zoom.4",
                    ],
                    map_core::DEFAULT_ZOOM,
                )
                .tooltip("atlas_map.settings.zoom.tooltip"),
            ),
        );
        let _ = registrar.categorize_setting("zoom", CAT_MAP);

        remember(
            &self.settings.corner,
            registrar.register_setting(
                SettingSpec::choice(
                    "corner",
                    "atlas_map.settings.corner",
                    [
                        "atlas_map.settings.corner.top_left",
                        "atlas_map.settings.corner.top_right",
                        "atlas_map.settings.corner.bottom_left",
                        "atlas_map.settings.corner.bottom_right",
                    ],
                    d.corner as usize,
                )
                .tooltip("atlas_map.settings.corner.tooltip"),
            ),
        );
        let _ = registrar.categorize_setting("corner", CAT_MAP);

        for (id, key, label) in [
            (KEY_GUI, "key.keyboard.m", "atlas_map.keys.open_gui"),
            (KEY_TOGGLE, "key.keyboard.n", "atlas_map.keys.toggle_map"),
            (KEY_ZOOM_IN, "key.keyboard.equal", "atlas_map.keys.zoom_in"),
            (KEY_ZOOM_OUT, "key.keyboard.minus", "atlas_map.keys.zoom_out"),
        ] {
            registrar.register_key_mapping(
                KeyRegistration::new(id, key)
                    .label(label)
                    .category(CAT_KEYS)
                    .context(KeyConflictContext::InGame),
            );
        }
    }

    fn client_setup(&self, ctx: &mut dyn ClientSetupContext, _: &mut ClientSetupEvent) {
        let path = waypoints::path(ctx.config_dir(), BOOK);
        let book = waypoints::load(&path);
        let mut core = lock(&self.core);
        core.book = book;
        core.book_path = path;
    }

    fn client_level_load(&self, host: &mut dyn ClientHost, ev: &mut ClientLevelLoadEvent<'_>) {
        {
            // Row indices are per book, so the selection and any status from the last world
            // would point at the wrong row; the typed name is kept for a quick re-use.
            let mut draft = lock(&self.draft);
            draft.selected = None;
            draft.scroll = 0;
            draft.status = screen::Status::None;
        }
        let mut core = lock(&self.core);
        core.dimension = ev.dimension.to_string();
        core.serial = core.serial.wrapping_add(1);
        core.painter.reset();
        core.preset = None;
        core.edits.clear();
        // Re-read the book so edits made in a text editor while the game was closed show up.
        if core.book_path.as_os_str().is_empty() {
            core.book_path = waypoints::path(host.config_dir(), BOOK);
        }
        core.book = waypoints::load(&core.book_path);
    }

    fn client_level_unload(&self, _: &mut dyn ClientHost, _: &mut ClientLevelUnloadEvent<'_>) {
        let mut core = lock(&self.core);
        core.painter.reset();
        core.edits.clear();
        core.preset = None;
    }

    fn client_tick_pre(&self, host: &mut dyn ClientHost, _: &mut ClientTickPreEvent) {
        if !host.on(MOD_ID) {
            return;
        }
        let prefs = self.prefs(host);
        let enabled_key = self.settings.enabled.get().copied();
        let zoom_key = self.settings.zoom.get().copied();

        let mut core = lock(&self.core);
        core.tick = core.tick.wrapping_add(1);
        core.map_key = enabled_key;
        core.prefs = prefs;
        if let Some(key) = zoom_key {
            let steps = host.setting_choice(key).unwrap_or(core.zoom as u32);
            core.zoom = (steps as usize).min(map_core::ZOOMS.len() - 1);
        }
        poll_keys(host, &mut core, self, prefs, zoom_key);

        if !prefs.enabled {
            core.painter.reset();
            core.hud = None;
            return;
        }
        core.painter.ensure_texture(host);

        // Block edits are patched straight away: nine reads each, at most eight a tick.
        let edits = std::mem::take(&mut core.edits);
        if let Some(level) = host.level(host.dimension()) {
            for pos in edits.iter().take(8) {
                if core.painter.shown().is_some() {
                    let _ = core.painter.repaint_block(host, level, *pos);
                }
            }
            core.edits.extend(edits.iter().skip(8));
        } else {
            core.edits.extend(edits);
        }

        let Some(player) = host.local_player() else {
            core.painter.reset();
            return;
        };
        let Some(pos) = player.entity().position(host) else {
            return;
        };
        let Some(level) = host.level(host.dimension()) else {
            return;
        };
        let feet = pos[1].floor() as i32;
        let slice = map_core::slice_for(prefs.cave_mode, feet, core.preset);
        let blocks_per_pixel = map_core::ZOOMS[core.zoom.min(map_core::ZOOMS.len() - 1)];
        let side = map_core::window_side(map_core::MAP_PX, blocks_per_pixel);
        // The level's own clock, in tenths of the sky's brightness: a sundown repaints the map
        // a few times, not sixty.
        let sky = host
            .level_day_time(level)
            .map_or(10, |ticks| (shade::sky_light(ticks) * 10.0).round() as u8);
        let wanted = map_core::ScanKey {
            epoch: core.serial,
            centre: [pos[0].floor() as i32, pos[2].floor() as i32],
            side,
            slice,
            hillshade: prefs.hillshade,
            sky,
        };
        // Re-aim whenever the window no longer matches: a new slice, a new zoom, or the player
        // walking far enough to matter. The painter itself decides whether that means reading
        // new ground or just snapping stored columns together, which costs no reads at all.
        let drift = map_core::drift_limit(side);
        let stale = match core.painter.shown() {
            None => true,
            Some(shown) => map_core::is_stale(shown, wanted, drift),
        };
        if stale && core.tick.wrapping_sub(core.last_scan_tick) >= map_core::REBUILD_COOLDOWN {
            core.painter.aim(host, wanted);
            core.last_scan_tick = core.tick;
        }
        let _ = core.painter.step(host, level, map_core::CELLS_PER_TICK);
    }

    fn client_block_changed(&self, host: &dyn ClientHost, ev: &mut ClientBlockChangedEvent<'_>) {
        if !host.on(MOD_ID) {
            return;
        }
        let mut core = lock(&self.core);
        if ev.dimension != host.dimension() {
            return;
        }
        if core.edits.len() >= 32 {
            core.edits.remove(0);
        }
        core.edits.push([ev.pos.x, ev.pos.y, ev.pos.z]);
    }

    fn render_gui_post(&self, host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
        if !host.on(MOD_ID) {
            return;
        }
        let prefs = self.prefs(host);
        if !prefs.enabled || host.hud_mode() != mod_api::HudMode::AllVisible {
            return;
        }
        let mut core = lock(&self.core);
        core.hud = hud::draw(host, event, &core, prefs);
    }

    /// A raw mouse button, after the game's own dispatch.
    ///
    /// This is the only place a HUD over the world can be clicked: `render_gui_post` draws but
    /// receives no input. A press inside one of the disc's buttons is acted on; anything else is
    /// left to the game, so the HUD never steals a tap meant for the world.
    fn mouse_button_post(&self, host: &mut dyn ClientHost, event: &mut MouseButtonPostEvent) {
        // Button 0 is the left button, which is also a finger on a touch screen.
        if event.button != 0 || !event.pressed || !host.on(MOD_ID) {
            return;
        }
        // A screen (inventory, chat, the waypoint page) owns the pointer: leave it alone.
        if !host.playing() {
            return;
        }
        let cursor = host.cursor();
        let mut core = lock(&self.core);
        let Some(frame) = core.hud else {
            return;
        };
        if frame.button_at(cursor).is_none() {
            return;
        }
        // A press that lands on a button is consumed: the frame is cleared so the same tap can
        // never fire twice, and the HUD is redrawn next frame with its new state.
        core.hud = None;
        let index = frame.button_at(cursor).expect("just checked");
        let zoom_key = self.settings.zoom.get().copied();
        match index {
            // The HUD switch: the same setting the `N` key and the waypoint page's button use.
            0 => {
                let key = core.map_key;
                core.painter.reset();
                drop(core);
                let _ = Mod::toggle_map(host, key);
            }
            1 => {
                Mod::zoom_by(host, &mut core, zoom_key, 1);
            }
            _ => {
                Mod::zoom_by(host, &mut core, zoom_key, -1);
            }
        }
    }

    fn submit_custom_geometry(
        &self,
        host: &dyn ClientHost,
        ev: &mut SubmitCustomGeometryEvent<'_>,
    ) {
        if !host.on(MOD_ID) {
            return;
        }
        let prefs = self.prefs(host);
        if !prefs.enabled || !prefs.waypoint_beams {
            return;
        }
        let core = lock(&self.core);
        let mut lines: Vec<WorldLine> = Vec::new();
        for wp in core.book.list(&core.dimension) {
            let height = 10.0;
            lines.push(WorldLine::new(
                [f64::from(wp.x) + 0.5, f64::from(wp.y), f64::from(wp.z) + 0.5],
                [
                    f64::from(wp.x) + 0.5,
                    f64::from(wp.y) + height,
                    f64::from(wp.z) + 0.5,
                ],
                wp.argb,
                2.0,
                WorldDepth::ThroughWalls,
            ));
            if lines.len() >= 128 {
                break;
            }
        }
        if !lines.is_empty() {
            let _ = ev.draw.lines(&lines);
        }
    }

    fn screen_init_post(&self, host: &dyn ClientHost, event: &mut ScreenInitPostEvent<'_>) {
        if event.screen.mod_screen != Some(MOD_ID) {
            return;
        }
        screen::init(host, event, Arc::clone(&self.core), Arc::clone(&self.draft));
    }

    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        if event.screen.mod_screen != Some(MOD_ID) {
            return;
        }
        screen::render(host, event, &self.core, &self.draft);
    }

    fn register_client_commands(
        &self,
        _: &mut dyn ClientHost,
        ev: &mut RegisterClientCommandsEvent<'_>,
    ) {
        let enabled = self.settings.enabled.get().copied();

        ev.commands.push(
            Command::new("atlas gui").executes_client(|host, _| Mod::open_gui(host)),
        );

        let status_core = Arc::clone(&self.core);
        ev.commands.push(Command::new("atlas").executes_client(move |host, _| {
            let state = lock(&status_core);
            status_sheet(host, &state)
        }));

        let cycle_core = Arc::clone(&self.core);
        ev.commands.push(Command::new("atlas slice").executes_client(move |host, _| {
            let mut state = lock(&cycle_core);
            Mod::cycle(host, &mut state)
        }));

        let pin_core = Arc::clone(&self.core);
        ev.commands.push(
            Command::new("atlas level [y:integer(-1024,1024)]").executes_client(move |host, cmd| {
                let preset = match cmd.argument("y") {
                    Some(mod_api::CommandArgumentValue::Integer(y)) => Some(*y),
                    _ => None,
                };
                let mut state = lock(&pin_core);
                Mod::pin_slice(host, &mut state, preset)
            }),
        );

        ev.commands.push(Command::new("atlas on").executes_client(move |host, _| {
            if let Some(key) = enabled {
                let _ = host.set_setting(key, mod_api::SettingValue::Toggle(true));
            }
            Some(1)
        }));
        ev.commands.push(Command::new("atlas off").executes_client(move |host, _| {
            if let Some(key) = enabled {
                let _ = host.set_setting(key, mod_api::SettingValue::Toggle(false));
            }
            Some(1)
        }));
        ev.commands.push(
            Command::new("atlas toggle")
                .executes_client(move |host, _| Mod::toggle_map(host, enabled)),
        );

        let wp_core = Arc::clone(&self.core);
        ev.commands.push(
            Command::new("atlas wp <name:string>").executes_client(move |host, cmd| {
                let Some(mod_api::CommandArgumentValue::String(name)) = cmd.argument("name")
                else {
                    return Some(0);
                };
                let name = name.clone();
                let message = {
                    let mut state = lock(&wp_core);
                    Mod::add_here(host, &mut state, &name)
                };
                match message {
                    Ok(saved) => {
                        let _ = host.chat_line(tr1(
                            "msg.added",
                            "Waypoint %s saved.",
                            text::s(saved),
                        ));
                        Some(1)
                    }
                    Err(message) => {
                        let _ = host.chat_line(message);
                        Some(0)
                    }
                }
            }),
        );

        let rm_core = Arc::clone(&self.core);
        ev.commands.push(
            Command::new("atlas rm <name:string>").executes_client(move |host, cmd| {
                let Some(mod_api::CommandArgumentValue::String(name)) = cmd.argument("name")
                else {
                    return Some(0);
                };
                let name = name.clone();
                let removed = {
                    let mut state = lock(&rm_core);
                    let dimension = state.dimension.clone();
                    let removed = state.book.remove(&dimension, &name);
                    if removed {
                        let _ = Mod::persist(host, &state);
                    }
                    removed
                };
                let line = if removed {
                    tr1("msg.removed", "Waypoint %s deleted.", text::s(name))
                } else {
                    tr0("msg.unknown", "No waypoint by that name.")
                };
                let _ = host.chat_line(line);
                Some(i32::from(removed))
            }),
        );
    }
}

/// Read the Controls bindings and act on a queued press.
///
/// The `Core` guard is taken only while the handles are read or stored, never while a press is
/// acted on: a press reports through the action bar and changes a setting, and holding the guard
/// across those would risk a second lock on the same `Core` from a callback.
fn poll_keys(
    host: &mut dyn ClientHost,
    core: &mut Core,
    this: &Mod,
    prefs: MapPrefs,
    zoom_key: Option<SettingKey>,
) {
    if !prefs.enabled {
        return;
    }
    let ids = [KEY_GUI, KEY_TOGGLE, KEY_ZOOM_IN, KEY_ZOOM_OUT];
    let mut pressed = [false; 4];
    let mut seen = [None; 4];
    for (index, id) in ids.iter().enumerate() {
        let handle = match index {
            0 => core.gui_key,
            1 => core.toggle_key,
            2 => core.zoom_in_key,
            _ => core.zoom_out_key,
        };
        let handle = match handle {
            Some(handle) => handle,
            None => match host.mod_key_mapping(MOD_ID, id) {
                Ok(handle) => handle,
                Err(_) => continue,
            },
        };
        seen[index] = Some(handle);
        match handle.consume_click(host) {
            Ok(clicked) => pressed[index] = clicked,
            // A refused read means the handle is stale; it is resolved again next tick.
            Err(_) => seen[index] = None,
        }
    }
    core.gui_key = seen[0];
    core.toggle_key = seen[1];
    core.zoom_in_key = seen[2];
    core.zoom_out_key = seen[3];

    if pressed[0] {
        let _ = host.mod_screen_open(MOD_ID);
    }
    if pressed[1] {
        let key = this.settings.enabled.get().copied();
        let _ = Mod::toggle_map(host, key);
    }
    if pressed[2] {
        Mod::zoom_by(host, core, zoom_key, 1);
    }
    if pressed[3] {
        Mod::zoom_by(host, core, zoom_key, -1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fresh() -> Core {
        Core::default()
    }

    #[test]
    fn defaults_are_phone_friendly_and_quiet() {
        let d = MapPrefs::default();
        assert!(d.enabled);
        assert!(!d.cave_mode, "surface map first, cave slice is opt-in");
        assert!(!d.radar, "radar never starts on by itself");
        assert_eq!(map_core::ZOOMS[map_core::DEFAULT_ZOOM], 1.0);
        assert!(d.hillshade, "relief is what makes the map read as land");
    }

    #[test]
    fn the_slice_follows_the_player_until_a_level_is_pinned() {
        let mut core = fresh();
        core.dimension = "minecraft:overworld".into();
        assert_eq!(Mod::cycle_slice(&mut core), None, "no saved levels: stays automatic");
        let dimension = core.dimension.clone();
        assert!(core.book.save_level(&dimension, "Cave", -20));
        assert!(core.book.save_level(&dimension, "Deep", -50));
        assert_eq!(Mod::cycle_slice(&mut core), Some(-20));
        assert_eq!(Mod::cycle_slice(&mut core), Some(-50));
        assert_eq!(Mod::cycle_slice(&mut core), None, "wraps back to automatic");
    }

    #[test]
    fn rows_show_levels_first_then_waypoints() {
        let mut core = fresh();
        core.dimension = "d".into();
        assert!(core.book.save_level("d", "Cave", -20));
        assert!(core.book.insert(
            "d",
            waypoints::Waypoint {
                x: 1,
                y: 2,
                z: 3,
                name: "Base".into(),
                argb: 0xFFFFFFFF,
            }
        ));
        let rows = screen::rows(&core);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].level, Some(-20));
        assert_eq!(rows[1].waypoint.as_deref(), Some("Base"));
    }
}

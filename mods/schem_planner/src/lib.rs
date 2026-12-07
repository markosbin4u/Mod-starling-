//! Schematic Build Planner for Starling Preview 8 (Minecraft `26.3`).
//!
//! Touch-first, bilingual (English / Arabic), strictly non-cheat build planning:
//! - imports `.litematic`, Sponge `.schem` (v1-v3), vanilla structure `.nbt` and MCEdit
//!   `.schematic` from `config/schematics/` using `schem-core`'s safe-Rust inflater
//!   (zero crates.io dependencies inside the `.smod`);
//! - maps transformed palette states through the live game registry (`Block.asItem`,
//!   `Item.maxStackSize`, localized `hoverName`), then caches a `PlacementPlan` keyed by
//!   `Placement::revision`;
//! - answers `/schem` with tappable load / move / rotate / mirror / layer / material / export
//!   controls and shows a personal (at most 15-line) `Sidebar` and/or action bar;
//! - scans at most `MAX_LAYER_PROBE` non-air cells once per entered layer, then updates counts
//!   in O(1) from `BlockChangedEvent.old` / `.new` when the edit is inside the placement AABB.
//!
//! Never places, breaks, rotates or gives blocks in the world, never runs world-edit commands,
//! performs no per-tick file I/O or full-volume scans, and ships no auto-printer.

// `deny` (not `forbid`) so Starling's prebuilt entry wrapper can attach its export shims.
#![deny(unsafe_code)]

mod commands;
mod session;
mod text;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use mod_api::{
    self, BlockChangedEvent, Hooks, Host, LevelHost, PlayerLoggedInEvent, PlayerLoggedOutEvent,
    RegisterCommandsEvent, Registrar, RegistrationContext, ServerHost, ServerStoppingEvent,
    ServerTickEvent, ServerTickPhase, SettingChangedEvent, SettingError, SettingKey, SettingSpec,
};

use session::{HUD_MIN_INTERVAL, Prefs, SAVE_DEBOUNCE_TICKS, Store, update_hud};

const MOD_ID: &str = "schem_planner";
const CAT_GENERAL: &str = "schem_planner.settings.general";
const CAT_HUD: &str = "schem_planner.settings.hud";
const CAT_PLANNER: &str = "schem_planner.settings.planner";
/// Refresh carried counts once per second for players whose personal HUD is visible
/// (item pickups and inventory moves do not fire `block_changed`).
const INVENTORY_REFRESH_TICKS: u64 = 20;

#[derive(Default)]
pub struct Settings {
    enabled: OnceLock<SettingKey>,
    include_fluids: OnceLock<SettingKey>,
    restore_on_join: OnceLock<SettingKey>,
    hud_mode: OnceLock<SettingKey>,
    hud_lines: OnceLock<SettingKey>,
    layer_scope: OnceLock<SettingKey>,
    range_span: OnceLock<SettingKey>,
    skip_empty_layers: OnceLock<SettingKey>,
    material_sort: OnceLock<SettingKey>,
}

pub struct Shared {
    settings: Settings,
    pub store: Mutex<Store>,
    hud_dirty: AtomicBool,
    sidebars_active: AtomicBool,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            store: Mutex::new(Store::default()),
            hud_dirty: AtomicBool::new(true),
            sidebars_active: AtomicBool::new(false),
        }
    }
}

fn remember(slot: &OnceLock<SettingKey>, registered: Result<SettingKey, SettingError>) {
    if let Ok(key) = registered {
        let _ = slot.set(key);
    }
}

fn flag(host: &dyn Host, slot: &OnceLock<SettingKey>, default: bool) -> bool {
    slot.get()
        .and_then(|&k| host.setting_bool(k).ok())
        .unwrap_or(default)
}

fn choice(host: &dyn Host, slot: &OnceLock<SettingKey>, default: u32) -> u32 {
    slot.get()
        .and_then(|&k| host.setting_choice(k).ok())
        .unwrap_or(default)
}

fn number(host: &dyn Host, slot: &OnceLock<SettingKey>, default: f64) -> f64 {
    let v = slot
        .get()
        .and_then(|&k| host.setting_f64(k).ok())
        .unwrap_or(default);
    if v.is_finite() { v } else { default }
}

impl Shared {
    pub fn prefs(&self, host: &dyn Host) -> Prefs {
        let d = Prefs::default();
        let span = number(host, &self.settings.range_span, f64::from(d.range_span));
        let lines = number(host, &self.settings.hud_lines, d.hud_lines as f64);
        Prefs {
            enabled: flag(host, &self.settings.enabled, d.enabled),
            include_fluids: flag(host, &self.settings.include_fluids, d.include_fluids),
            restore_on_join: flag(host, &self.settings.restore_on_join, d.restore_on_join),
            hud_mode: choice(host, &self.settings.hud_mode, d.hud_mode).min(3),
            hud_lines: (lines.round() as usize).clamp(1, 9),
            layer_scope: choice(host, &self.settings.layer_scope, d.layer_scope).min(4),
            range_span: (span.round() as i32).clamp(2, 16),
            skip_empty_layers: flag(
                host,
                &self.settings.skip_empty_layers,
                d.skip_empty_layers,
            ),
            material_sort: schem_core::plan::MaterialSort::from_index(choice(
                host,
                &self.settings.material_sort,
                0,
            )),
        }
    }
}

#[derive(Default)]
pub struct SchemPlanner {
    shared: Arc<Shared>,
}

#[mod_api::sunrise_mod]
impl Hooks for SchemPlanner {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        let s = &self.shared.settings;
        let d = Prefs::default();

        remember(
            &s.enabled,
            r.register_setting(
                SettingSpec::toggle("enabled", "schem_planner.settings.enabled", d.enabled)
                    .tooltip("schem_planner.settings.enabled.tooltip"),
            ),
        );
        let _ = r.categorize_setting("enabled", CAT_GENERAL);
        remember(
            &s.restore_on_join,
            r.register_setting(
                SettingSpec::toggle(
                    "restore_on_join",
                    "schem_planner.settings.restore_on_join",
                    d.restore_on_join,
                )
                .tooltip("schem_planner.settings.restore_on_join.tooltip"),
            ),
        );
        let _ = r.categorize_setting("restore_on_join", CAT_GENERAL);

        remember(
            &s.hud_mode,
            r.register_setting(
                SettingSpec::choice(
                    "hud_mode",
                    "schem_planner.settings.hud_mode",
                    [
                        "schem_planner.settings.hud_mode.off",
                        "schem_planner.settings.hud_mode.sidebar",
                        "schem_planner.settings.hud_mode.actionbar",
                        "schem_planner.settings.hud_mode.both",
                    ],
                    d.hud_mode as usize,
                )
                .tooltip("schem_planner.settings.hud_mode.tooltip"),
            ),
        );
        let _ = r.categorize_setting("hud_mode", CAT_HUD);
        remember(
            &s.hud_lines,
            r.register_setting(
                SettingSpec::range(
                    "hud_lines",
                    "schem_planner.settings.hud_lines",
                    1.0,
                    9.0,
                    1.0,
                    d.hud_lines as f64,
                )
                .tooltip("schem_planner.settings.hud_lines.tooltip"),
            ),
        );
        let _ = r.categorize_setting("hud_lines", CAT_HUD);
        let _ = r.show_setting_when_choice("hud_lines", "hud_mode", 1);

        remember(
            &s.include_fluids,
            r.register_setting(
                SettingSpec::toggle(
                    "include_fluids",
                    "schem_planner.settings.include_fluids",
                    d.include_fluids,
                )
                .tooltip("schem_planner.settings.include_fluids.tooltip"),
            ),
        );
        let _ = r.categorize_setting("include_fluids", CAT_PLANNER);
        remember(
            &s.layer_scope,
            r.register_setting(
                SettingSpec::choice(
                    "layer_scope",
                    "schem_planner.settings.layer_scope",
                    [
                        "schem_planner.settings.layer_scope.all",
                        "schem_planner.settings.layer_scope.single",
                        "schem_planner.settings.layer_scope.above",
                        "schem_planner.settings.layer_scope.below",
                        "schem_planner.settings.layer_scope.range",
                    ],
                    d.layer_scope as usize,
                )
                .tooltip("schem_planner.settings.layer_scope.tooltip"),
            ),
        );
        let _ = r.categorize_setting("layer_scope", CAT_PLANNER);
        remember(
            &s.range_span,
            r.register_setting(
                SettingSpec::range(
                    "range_span",
                    "schem_planner.settings.range_span",
                    2.0,
                    16.0,
                    1.0,
                    f64::from(d.range_span),
                )
                .tooltip("schem_planner.settings.range_span.tooltip"),
            ),
        );
        let _ = r.categorize_setting("range_span", CAT_PLANNER);
        let _ = r.show_setting_when_choice("range_span", "layer_scope", 4);
        remember(
            &s.skip_empty_layers,
            r.register_setting(
                SettingSpec::toggle(
                    "skip_empty_layers",
                    "schem_planner.settings.skip_empty_layers",
                    d.skip_empty_layers,
                )
                .tooltip("schem_planner.settings.skip_empty_layers.tooltip"),
            ),
        );
        let _ = r.categorize_setting("skip_empty_layers", CAT_PLANNER);
        remember(
            &s.material_sort,
            r.register_setting(
                SettingSpec::choice(
                    "material_sort",
                    "schem_planner.settings.material_sort",
                    [
                        "schem_planner.settings.material_sort.to_gather",
                        "schem_planner.settings.material_sort.total",
                        "schem_planner.settings.material_sort.name",
                    ],
                    0,
                )
                .tooltip("schem_planner.settings.material_sort.tooltip"),
            ),
        );
        let _ = r.categorize_setting("material_sort", CAT_PLANNER);
    }

    fn register_commands(&self, _: &mut dyn ServerHost, ev: &mut RegisterCommandsEvent<'_>) {
        commands::register(&self.shared, ev);
    }

    fn player_logged_in(&self, host: &mut dyn ServerHost, ev: &mut PlayerLoggedInEvent<'_>) {
        if !host.on(MOD_ID) {
            return;
        }
        let prefs = self.shared.prefs(host);
        if !prefs.enabled {
            return;
        }
        if let Some(player) = host.player(ev.player) {
            let _ = commands::restore_on_join(&self.shared, host, player, prefs);
        }
    }

    fn player_logged_out(&self, host: &mut dyn ServerHost, ev: &mut PlayerLoggedOutEvent<'_>) {
        let mut store = Store::lock(&self.shared.store);
        let had_sidebar = store
            .sessions
            .get(&ev.player)
            .is_some_and(|s| s.sidebar_shown);
        store.sessions.remove(&ev.player);
        let now = store.tick;
        store.ensure_saved_loaded(host);
        store.mark_saved(ev.player, now);
        let _ = store.flush_saved(host);
        drop(store);
        if had_sidebar && let Some(player) = host.player(ev.player) {
            let _ = player.set_sidebar(host, None);
        }
    }

    fn block_changed(&self, level: &dyn LevelHost, ev: &mut BlockChangedEvent) {
        let mut store = Store::lock(&self.shared.store);
        if store.sessions.is_empty() {
            return;
        }
        let pos = [ev.pos.x, ev.pos.y, ev.pos.z];
        // `LevelDimension` -> `LevelKey` -> canonical "namespace:path", matching `Host::player_dimension`.
        let ev_dim = ev.dimension.key().id();
        let states = level.block_states();
        let mut touched = false;
        for session in store.sessions.values_mut() {
            // Cheap AABB + dimension gate before any palette or state work.
            if session.dimension == ev_dim && session.placement.in_bounds(pos) {
                session.on_block_changed(&states, ev_dim, pos, ev.old, ev.new);
                touched = true;
            }
        }
        drop(store);
        if touched {
            self.shared.hud_dirty.store(true, Ordering::Relaxed);
        }
    }

    fn server_tick(&self, host: &mut dyn ServerHost, ev: &mut ServerTickEvent<'_>) {
        if !matches!(
            ev.phase,
            ServerTickPhase::ServerTickEnd {
                world_running: true
            }
        ) {
            return;
        }
        let prefs = self.shared.prefs(host);
        let enabled = host.on(MOD_ID) && prefs.enabled;
        let players = if enabled || self.shared.sidebars_active.load(Ordering::Relaxed) {
            host.players().server_players()
        } else {
            Vec::new()
        };

        let mut store = Store::lock(&self.shared.store);
        store.tick = store.tick.wrapping_add(1);
        let now = store.tick;

        if store.state_dirty && now.saturating_sub(store.last_edit_tick) >= SAVE_DEBOUNCE_TICKS {
            let _ = store.flush_saved(host);
        }

        if !enabled {
            if self.shared.sidebars_active.swap(false, Ordering::Relaxed) {
                for p in players {
                    if let Some(s) = store.sessions.get_mut(&p.uuid())
                        && s.sidebar_shown
                    {
                        let _ = p.set_sidebar(host, None);
                        s.sidebar_shown = false;
                    }
                }
            }
            return;
        }
        if store.sessions.is_empty() {
            return;
        }

        let dirty = self.shared.hud_dirty.swap(false, Ordering::Relaxed);
        let periodic = now.is_multiple_of(HUD_MIN_INTERVAL);
        if !dirty && !periodic {
            return;
        }
        let refresh_inv = now.is_multiple_of(INVENTORY_REFRESH_TICKS);
        let mut any_sidebar = false;
        for p in players {
            let uuid = p.uuid();
            let Some(session) = store.sessions.get_mut(&uuid) else {
                continue;
            };
            if refresh_inv && session.effective_hud(prefs) != 0 {
                session.inv_dirty = true;
            }
            update_hud(host, p, session, prefs, now, false);
            any_sidebar |= session.sidebar_shown;
        }
        self.shared
            .sidebars_active
            .store(any_sidebar, Ordering::Relaxed);
    }

    fn server_stopping(&self, host: &mut dyn ServerHost, _: &mut ServerStoppingEvent) {
        let mut store = Store::lock(&self.shared.store);
        let players = host.players().server_players();
        let now = store.tick;
        for p in players {
            let uuid = p.uuid();
            // End the shared `sessions` borrow before `Store::mark_saved` takes `&mut self`.
            let Some(had_sidebar) = store.sessions.get(&uuid).map(|s| s.sidebar_shown) else {
                continue;
            };
            if had_sidebar {
                let _ = p.set_sidebar(host, None);
            }
            store.mark_saved(uuid, now);
        }
        store.sessions.clear();
        let _ = store.flush_saved(host);
        self.shared.sidebars_active.store(false, Ordering::Relaxed);
    }

    fn setting_changed(&self, host: &dyn Host, _: &mut SettingChangedEvent<'_>) {
        let prefs = self.shared.prefs(host);
        let mut store = Store::lock(&self.shared.store);
        for session in store.sessions.values_mut() {
            // Only fluid inclusion changes plan contents; other settings take effect on next HUD read.
            if session.plan.include_fluids != prefs.include_fluids {
                session.rebuild(host, prefs.include_fluids);
            } else {
                session.invalidate_hud();
            }
        }
        if !prefs.enabled {
            self.shared.sidebars_active.store(true, Ordering::Relaxed);
        }
        drop(store);
        self.shared.hud_dirty.store(true, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_prefs_fit_phone_sidebar_budget() {
        let p = Prefs::default();
        assert!(p.enabled);
        assert!((1..=9).contains(&p.hud_lines));
        // Title + up to 5 status lines + 9 material rows <= 15 vanilla sidebar slots.
        assert!(5 + p.hud_lines <= 15);
        assert!((2..=16).contains(&p.range_span));
    }

    #[test]
    fn shared_prefs_without_registered_keys_use_defaults() {
        struct NoGame;
        impl Host for NoGame {}
        mod_api::impl_host_areas!(NoGame);
        let shared = Shared::default();
        // Unregistered OnceLocks take the default branch without touching NoGame's unimplemented areas.
        let prefs = shared.prefs(&NoGame);
        assert_eq!(prefs, Prefs::default());
    }
}

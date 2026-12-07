//! Schematic Build Planner for Starling Preview 8 (Minecraft `26.3`).
//!
//! Touch-first, bilingual (English / Arabic) build planning with a Litematica-style world hologram:
//! - imports `.litematic`, Sponge `.schem` (v1-v3), vanilla structure `.nbt` and MCEdit
//!   `.schematic` from `config/schematics/` using `schem-core`'s safe-Rust inflater
//!   (zero crates.io dependencies inside the `.smod`);
//! - maps transformed palette states through the live game registry (`Block.asItem`,
//!   `Item.maxStackSize`, localized `hoverName`), then caches a `PlacementPlan` keyed by
//!   `Placement::revision`;
//! - renders true block-state ghost copies and five-color verifier shells (`Follow layer` / `All`
//!   / `Off`), placement/layer guides, and an optional typed `schem_planner:holo` sync whose client
//!   extraction is tick-budgeted and whose render hook performs zero world or file reads;
//! - answers `/schem` and `/schem holo` with tappable load / move / rotate / mirror / layer /
//!   hologram / material / export controls and shows a personal (≤15-line) `Sidebar`/action bar;
//! - scans at most `MAX_LAYER_PROBE` non-air cells once per entered layer, then updates counts
//!   in O(1) from `BlockChangedEvent.old` / `.new` when the edit is inside the placement AABB.
//!
//! Public/community-build safe: never places, breaks, rotates or gives blocks in the world, never
//! runs world-edit commands or sends world-changing packets, performs no per-tick file I/O or
//! full-volume scans, and ships no automated block placement.

// `deny` (not `forbid`) so Starling's prebuilt entry wrapper can attach its export shims.
#![deny(unsafe_code)]

mod commands;
mod holo;
mod holo_core;
mod session;
mod text;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use mod_api::{
    self, BlockChangedEvent, ChunkLoadEvent, ClientBlockChangedEvent, ClientChunkLoadEvent,
    ClientHost, ClientLevelLoadEvent, ClientLevelUnloadEvent, ClientReloadHost,
    ClientResourcesReloadedEvent, ClientSetupContext, ClientSetupEvent, ClientTickPreEvent, Hooks,
    Host, LevelHost, PlayerChangedDimensionEvent, PlayerLoggedInEvent, PlayerLoggedOutEvent,
    PlayerRespawnedEvent,
    RegisterClientCommandsEvent, RegisterCommandsEvent, Registrar, RegistrationContext, ServerHost,
    ServerStoppingEvent, ServerTickEvent, ServerTickPhase, SettingChangedEvent, SettingError,
    SettingKey, SettingSpec, SubmitCustomGeometryEvent,
};

use holo::HoloHub;
use holo_core::{HoloColors, HoloMode, PlacedStyle};
use session::{
    HOLO_FLUSH_INTERVAL, HUD_MIN_INTERVAL, Prefs, SAVE_DEBOUNCE_TICKS, Store, holo_sig, update_hud,
};

const MOD_ID: &str = "schem_planner";
const CAT_GENERAL: &str = "schem_planner.settings.general";
const CAT_HUD: &str = "schem_planner.settings.hud";
const CAT_PLANNER: &str = "schem_planner.settings.planner";
const CAT_HOLO: &str = "schem_planner.settings.hologram";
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
    holo_mode: OnceLock<SettingKey>,
    holo_placed: OnceLock<SettingKey>,
    holo_box: OnceLock<SettingKey>,
    holo_alpha: OnceLock<SettingKey>,
    holo_overlay_alpha: OnceLock<SettingKey>,
    holo_radius: OnceLock<SettingKey>,
    holo_max_models: OnceLock<SettingKey>,
    holo_max_quads: OnceLock<SettingKey>,
    holo_max_sections: OnceLock<SettingKey>,
    holo_cull_inner: OnceLock<SettingKey>,
    holo_show_extra: OnceLock<SettingKey>,
    holo_color_missing: OnceLock<SettingKey>,
    holo_color_wrong_block: OnceLock<SettingKey>,
    holo_color_wrong_state: OnceLock<SettingKey>,
    holo_color_extra: OnceLock<SettingKey>,
    holo_color_placed: OnceLock<SettingKey>,
}

pub struct Shared {
    settings: Settings,
    pub store: Mutex<Store>,
    pub holo: HoloHub,
    hud_dirty: AtomicBool,
    sidebars_active: AtomicBool,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            store: Mutex::new(Store::default()),
            holo: HoloHub::default(),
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

fn rgb(host: &dyn Host, slot: &OnceLock<SettingKey>, default: u32) -> u32 {
    slot.get()
        .and_then(|&k| host.setting_color(k).ok())
        .unwrap_or(default)
        & 0x00FF_FFFF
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
        let st = &self.settings;
        let alpha = number(host, &st.holo_alpha, f64::from(d.holo_alpha));
        let overlay = number(host, &st.holo_overlay_alpha, f64::from(d.holo_overlay_alpha));
        let radius = number(host, &st.holo_radius, f64::from(d.holo_radius));
        let max_models = number(host, &st.holo_max_models, d.holo_max_models as f64);
        let max_quads = number(host, &st.holo_max_quads, d.holo_max_quads as f64);
        let max_sections = number(host, &st.holo_max_sections, d.holo_max_sections as f64);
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
            holo_mode: HoloMode::from_u32(choice(host, &st.holo_mode, d.holo_mode as u32)),
            holo_placed: PlacedStyle::from_u32(choice(
                host,
                &st.holo_placed,
                d.holo_placed as u32,
            )),
            holo_box: flag(host, &st.holo_box, d.holo_box),
            holo_alpha: (alpha.round() as u32).clamp(12, 90),
            holo_overlay_alpha: (overlay.round() as u32).min(80),
            holo_radius: (radius.round() as u32).clamp(16, 192),
            holo_max_models: (max_models.round() as usize).clamp(256, 16_384),
            holo_max_quads: (max_quads.round() as usize).clamp(256, 32_768),
            holo_max_sections: (max_sections.round() as usize).clamp(4, 256),
            holo_cull_inner: flag(host, &st.holo_cull_inner, d.holo_cull_inner),
            holo_show_extra: flag(host, &st.holo_show_extra, d.holo_show_extra),
            holo_colors: HoloColors {
                missing: rgb(host, &st.holo_color_missing, d.holo_colors.missing),
                wrong_block: rgb(host, &st.holo_color_wrong_block, d.holo_colors.wrong_block),
                wrong_state: rgb(host, &st.holo_color_wrong_state, d.holo_colors.wrong_state),
                extra: rgb(host, &st.holo_color_extra, d.holo_colors.extra),
                placed: rgb(host, &st.holo_color_placed, d.holo_colors.placed),
            },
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

        remember(
            &s.holo_mode,
            r.register_setting(
                SettingSpec::choice(
                    "holo_mode",
                    "schem_planner.settings.holo_mode",
                    [
                        "schem_planner.settings.holo_mode.layer",
                        "schem_planner.settings.holo_mode.all",
                        "schem_planner.settings.holo_mode.off",
                    ],
                    d.holo_mode as usize,
                )
                .tooltip("schem_planner.settings.holo_mode.tooltip"),
            ),
        );
        let _ = r.categorize_setting("holo_mode", CAT_HOLO);
        remember(
            &s.holo_placed,
            r.register_setting(
                SettingSpec::choice(
                    "holo_placed",
                    "schem_planner.settings.holo_placed",
                    [
                        "schem_planner.settings.holo_placed.faint",
                        "schem_planner.settings.holo_placed.hidden",
                    ],
                    d.holo_placed as usize,
                )
                .tooltip("schem_planner.settings.holo_placed.tooltip"),
            ),
        );
        let _ = r.categorize_setting("holo_placed", CAT_HOLO);
        remember(
            &s.holo_box,
            r.register_setting(
                SettingSpec::toggle("holo_box", "schem_planner.settings.holo_box", d.holo_box)
                    .tooltip("schem_planner.settings.holo_box.tooltip"),
            ),
        );
        let _ = r.categorize_setting("holo_box", CAT_HOLO);
        remember(
            &s.holo_alpha,
            r.register_setting(
                SettingSpec::range(
                    "holo_alpha",
                    "schem_planner.settings.holo_alpha",
                    12.0,
                    90.0,
                    1.0,
                    f64::from(d.holo_alpha),
                )
                .tooltip("schem_planner.settings.holo_alpha.tooltip"),
            ),
        );
        let _ = r.categorize_setting("holo_alpha", CAT_HOLO);
        remember(
            &s.holo_overlay_alpha,
            r.register_setting(
                SettingSpec::range(
                    "holo_overlay_alpha",
                    "schem_planner.settings.holo_overlay_alpha",
                    0.0,
                    80.0,
                    1.0,
                    f64::from(d.holo_overlay_alpha),
                )
                .tooltip("schem_planner.settings.holo_overlay_alpha.tooltip"),
            ),
        );
        let _ = r.categorize_setting("holo_overlay_alpha", CAT_HOLO);
        remember(
            &s.holo_radius,
            r.register_setting(
                SettingSpec::range(
                    "holo_radius",
                    "schem_planner.settings.holo_radius",
                    16.0,
                    192.0,
                    8.0,
                    f64::from(d.holo_radius),
                )
                .tooltip("schem_planner.settings.holo_radius.tooltip"),
            ),
        );
        let _ = r.categorize_setting("holo_radius", CAT_HOLO);
        remember(
            &s.holo_max_models,
            r.register_setting(
                SettingSpec::range(
                    "holo_max_models",
                    "schem_planner.settings.holo_max_models",
                    256.0,
                    16_384.0,
                    256.0,
                    d.holo_max_models as f64,
                )
                .tooltip("schem_planner.settings.holo_max_models.tooltip"),
            ),
        );
        let _ = r.categorize_setting("holo_max_models", CAT_HOLO);
        remember(
            &s.holo_max_quads,
            r.register_setting(
                SettingSpec::range(
                    "holo_max_quads",
                    "schem_planner.settings.holo_max_quads",
                    256.0,
                    32_768.0,
                    256.0,
                    d.holo_max_quads as f64,
                )
                .tooltip("schem_planner.settings.holo_max_quads.tooltip"),
            ),
        );
        let _ = r.categorize_setting("holo_max_quads", CAT_HOLO);
        remember(
            &s.holo_max_sections,
            r.register_setting(
                SettingSpec::range(
                    "holo_max_sections",
                    "schem_planner.settings.holo_max_sections",
                    4.0,
                    256.0,
                    4.0,
                    d.holo_max_sections as f64,
                )
                .tooltip("schem_planner.settings.holo_max_sections.tooltip"),
            ),
        );
        let _ = r.categorize_setting("holo_max_sections", CAT_HOLO);
        remember(
            &s.holo_cull_inner,
            r.register_setting(
                SettingSpec::toggle(
                    "holo_cull_inner",
                    "schem_planner.settings.holo_cull_inner",
                    d.holo_cull_inner,
                )
                .tooltip("schem_planner.settings.holo_cull_inner.tooltip"),
            ),
        );
        let _ = r.categorize_setting("holo_cull_inner", CAT_HOLO);
        remember(
            &s.holo_show_extra,
            r.register_setting(
                SettingSpec::toggle(
                    "holo_show_extra",
                    "schem_planner.settings.holo_show_extra",
                    d.holo_show_extra,
                )
                .tooltip("schem_planner.settings.holo_show_extra.tooltip"),
            ),
        );
        let _ = r.categorize_setting("holo_show_extra", CAT_HOLO);

        let dc = d.holo_colors;
        for (slot, key, default) in [
            (&s.holo_color_missing, "holo_color_missing", dc.missing),
            (&s.holo_color_wrong_block, "holo_color_wrong_block", dc.wrong_block),
            (&s.holo_color_wrong_state, "holo_color_wrong_state", dc.wrong_state),
            (&s.holo_color_extra, "holo_color_extra", dc.extra),
            (&s.holo_color_placed, "holo_color_placed", dc.placed),
        ] {
            // `key` is one of the five fixed ASCII literals above; build translation keys without
            // dynamic `tr*` so EN/AR parity stays statically checkable.
            let label = match key {
                "holo_color_missing" => "schem_planner.settings.holo_color_missing",
                "holo_color_wrong_block" => "schem_planner.settings.holo_color_wrong_block",
                "holo_color_wrong_state" => "schem_planner.settings.holo_color_wrong_state",
                "holo_color_extra" => "schem_planner.settings.holo_color_extra",
                _ => "schem_planner.settings.holo_color_placed",
            };
            let tip = match key {
                "holo_color_missing" => "schem_planner.settings.holo_color_missing.tooltip",
                "holo_color_wrong_block" => "schem_planner.settings.holo_color_wrong_block.tooltip",
                "holo_color_wrong_state" => "schem_planner.settings.holo_color_wrong_state.tooltip",
                "holo_color_extra" => "schem_planner.settings.holo_color_extra.tooltip",
                _ => "schem_planner.settings.holo_color_placed.tooltip",
            };
            remember(
                slot,
                r.register_setting(SettingSpec::color(key, label, default).tooltip(tip)),
            );
            let _ = r.categorize_setting(key, CAT_HOLO);
        }
        self.shared.holo.register_payload(r);
    }

    // ANCHOR: client hooks -----------------------------------------------------
    fn client_setup(&self, ctx: &mut dyn ClientSetupContext, _: &mut ClientSetupEvent) {
        self.shared.holo.client_setup(ctx);
    }

    fn client_resources_reloaded(
        &self,
        ctx: &dyn ClientReloadHost,
        _: &mut ClientResourcesReloadedEvent,
    ) {
        self.shared.holo.resources_reloaded(ctx);
    }

    fn client_level_load(&self, _: &mut dyn ClientHost, ev: &mut ClientLevelLoadEvent<'_>) {
        self.shared.holo.level_load(ev.dimension);
    }

    fn client_level_unload(&self, _: &mut dyn ClientHost, ev: &mut ClientLevelUnloadEvent<'_>) {
        self.shared.holo.level_unload(ev.dimension);
    }

    fn client_block_changed(&self, _: &dyn ClientHost, ev: &mut ClientBlockChangedEvent<'_>) {
        self.shared
            .holo
            .client_block_changed(ev.dimension, [ev.pos.x, ev.pos.y, ev.pos.z]);
    }

    fn client_chunk_load(&self, _: &mut dyn ClientHost, ev: &mut ClientChunkLoadEvent<'_>) {
        self.shared.holo.client_chunk_load(ev.dimension, ev.chunk);
    }

    fn client_tick_pre(&self, host: &mut dyn ClientHost, _: &mut ClientTickPreEvent) {
        self.shared.holo.tick(&self.shared, host);
    }

    fn register_client_commands(&self, _: &mut dyn ClientHost, ev: &mut RegisterClientCommandsEvent<'_>) {
        self.shared.holo.register_client_commands(ev);
    }

    fn submit_custom_geometry(&self, host: &dyn ClientHost, ev: &mut SubmitCustomGeometryEvent<'_>) {
        self.shared.holo.submit(host, ev);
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
            let restored = commands::restore_on_join(&self.shared, host, player, prefs);
            if !restored {
                self.shared
                    .holo
                    .sync_player(&self.shared, host, player, prefs, true);
            }
        }
    }

    fn player_changed_dimension(
        &self,
        host: &mut dyn ServerHost,
        ev: &mut PlayerChangedDimensionEvent<'_>,
    ) {
        if !host.on(MOD_ID) {
            return;
        }
        let prefs = self.shared.prefs(host);
        if prefs.enabled && let Some(player) = host.player(ev.player) {
            self.shared
                .holo
                .sync_player(&self.shared, host, player, prefs, true);
        }
    }

    fn player_respawned(&self, host: &mut dyn ServerHost, ev: &mut PlayerRespawnedEvent<'_>) {
        if !host.on(MOD_ID) {
            return;
        }
        let prefs = self.shared.prefs(host);
        if prefs.enabled && let Some(player) = host.player(ev.player) {
            self.shared
                .holo
                .sync_player(&self.shared, host, player, prefs, true);
        }
    }

    fn chunk_load(&self, _: &mut dyn ServerHost, ev: &mut ChunkLoadEvent<'_>) {
        let mut store = Store::lock(&self.shared.store);
        if store.sessions.is_empty() {
            return;
        }
        for session in store.sessions.values_mut() {
            if session.dimension == ev.dimension && session.holo_intersects_chunk(ev.chunk) {
                session.mark_holo_chunk(ev.chunk);
            }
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
            if session.dimension == ev_dim {
                if session.placement.in_bounds(pos) {
                    session.on_block_changed(&states, ev_dim, pos, ev.old, ev.new);
                    touched = true;
                }
                if session.holo_touches(pos) {
                    session.mark_holo_pos(pos);
                }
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
            let clear_holo = self.shared.sidebars_active.swap(false, Ordering::Relaxed);
            let mut holo_offline = Vec::new();
            for p in players {
                if let Some(s) = store.sessions.get_mut(&p.uuid()) {
                    if clear_holo && s.sidebar_shown {
                        let _ = p.set_sidebar(host, None);
                        s.sidebar_shown = false;
                    }
                    if s.last_holo_sig.is_some() && now.saturating_sub(s.last_holo_flush_tick) >= HOLO_FLUSH_INTERVAL {
                        holo_offline.push((p, s.dimension.clone()));
                    }
                }
            }
            drop(store);
            for (p, dim) in holo_offline {
                self.shared.holo.send_cleared(&self.shared, host, p, dim);
            }
            return;
        }
        if store.sessions.is_empty() {
            return;
        }

        let dirty = self.shared.hud_dirty.swap(false, Ordering::Relaxed);
        let periodic = now.is_multiple_of(HUD_MIN_INTERVAL);
        if !dirty && !periodic && !now.is_multiple_of(HOLO_FLUSH_INTERVAL) {
            return;
        }
        let refresh_inv = now.is_multiple_of(INVENTORY_REFRESH_TICKS);
        let flush_holo = now.is_multiple_of(HOLO_FLUSH_INTERVAL);
        let mut any_sidebar = false;
        let mut holo_players = Vec::new();
        for p in players {
            let uuid = p.uuid();
            let Some(session) = store.sessions.get_mut(&uuid) else {
                continue;
            };
            if refresh_inv && session.effective_hud(prefs) != 0 {
                session.inv_dirty = true;
            }
            if dirty || periodic {
                update_hud(host, p, session, prefs, now, false);
            }
            any_sidebar |= session.sidebar_shown;
            if flush_holo {
                let sig = holo_sig(&session.holo_sync(prefs));
                if session.holo_pending() || session.last_holo_sig != Some(sig) {
                    holo_players.push(p);
                }
            }
        }
        self.shared
            .sidebars_active
            .store(any_sidebar, Ordering::Relaxed);
        drop(store);
        for p in holo_players {
            self.shared
                .holo
                .sync_player(&self.shared, host, p, prefs, false);
        }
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

    fn setting_changed(&self, host: &dyn Host, ev: &mut SettingChangedEvent<'_>) {
        let prefs = self.shared.prefs(host);
        if ev.key.starts_with("holo_") {
            self.shared.holo.invalidate_settings();
        }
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
        assert_eq!(p.holo_mode, HoloMode::Layer);
        assert_eq!(p.holo_placed, PlacedStyle::Faint);
        assert!((12..=90).contains(&p.holo_alpha));
        assert!((16..=192).contains(&p.holo_radius));
        assert!(p.holo_max_models <= 16_384);
        assert!(p.holo_max_quads <= 32_768);
        assert!((4..=256).contains(&p.holo_max_sections));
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

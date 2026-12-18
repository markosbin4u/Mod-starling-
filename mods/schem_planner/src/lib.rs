//! Litematica — unofficial Litematica-style port for Starling Preview 8 (Minecraft `26.3`).
//!
//! Touch-first, bilingual (English / Arabic) build planning with a Litematica-style world hologram:
//! - imports `.litematic`, Sponge `.schem` (v1-v3), vanilla structure `.nbt` and MCEdit
//!   `.schematic` from `config/schematics/` using `schem-core`'s safe-Rust inflater
//!   (zero crates.io dependencies inside the `.smod`);
//! - maps transformed palette states through the live game registry (`Block.asItem`,
//!   `Item.maxStackSize`, localized `hoverName`), then caches a `PlacementPlan` keyed by
//!   `Placement::revision`;
//! - renders true-colour block-state ghost models plus `Models` / `Balanced` / `Full` verifier
//!   tint (shared same-status shell faces are drawn once, never double-blended) and an
//!   `Off` / `Layer` (single floor-`Y` ring) / `Box` guide over typed `schem_planner:holo` v3 whose
//!   client extraction is tick-budgeted and whose render hook performs zero world or file reads;
//! - answers `/schem` (and `/schem holo`) with one unified, touch-friendly panel covering load,
//!   feet-Y / ground anchors, layer, hologram, auto-place, materials and export, plus a compact
//!   (≤15-line) `Sidebar`/action bar separating layer progress from whole-scope material totals;
//! - provides rebindable vanilla Controls (`/schemkeys`) backed by a rate-limited, closed typed
//!   `schem_planner:control` v2 C2S enum (14 actions incl. `ToggleEasyPlace`), with full `/schem`
//!   command + tappable chat-button parity;
//! - Default-ON (per-session `/schem easy off` opt-out, policy-gated) Litematica-style **Easy Place**
//!   (`easy_core` / `easy_place`):
//!   `interaction_key_mapping_triggered` (Use, main hand — touch Place included) traces the look ray
//!   through cached `HoloSync` v3 + `SectionPlan::slot_at`, sends one closed `EasyPlaceRequest` over
//!   optional `schem_planner:easy` v1 outside the client lock, and cancels vanilla Use only when that
//!   send is accepted; the server re-checks policy/opt-in/pacing/`load_id`/layer/dimension/reach + look
//!   vector/live `Missing` with `Store` dropped, then runs `auto_place::place_missing_candidate`.
//! - scans at most `MAX_LAYER_PROBE` non-air cells once per entered layer, then updates counts
//!   in O(1) from `BlockChangedEvent.old` / `.new` when the edit is inside the placement AABB;
//! - offers an **opt-in (default OFF)** Survival-fair auto-placer in `auto_place`: real pristine
//!   inventory only, reach / dimension / game-mode / build-permission / world-border / survival /
//!   obstruction checks, bounded per-tick probes, and one `host.transaction` per block combining
//!   `player.place_block` with stack decrements so refusals roll back block and items together.
//!
//! Community-build safe: no world-edit commands, no client world-mutation packets, no item
//! fabrication, never breaks or overwrites wrong blocks, no per-tick file I/O or full-volume scans.

// `deny` (not `forbid`) so Starling's prebuilt entry wrapper can attach its export shims.
#![deny(unsafe_code)]

mod auto_core;
mod bar_core;
mod build;
mod build_core;
mod ui_core;
mod ui_glass;
mod ui_paint;
mod ui_screen;
mod auto_place;
mod commands;
mod controls;
mod easy_core;
mod easy_place;
mod holo;
mod holo_core;
mod ui_materials_screen;
mod ui_files_screen;
mod materials;
mod holo_save;
mod session;
mod text;

/// The HUD layer the touch bar draws in; one per mod, so the id is namespaced.
const BAR_LAYER_ID: &str = "schem_planner:bar";

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use mod_api::{
    self, BlockChangedEvent, ChunkLoadEvent, ClientBlockChangedEvent, ClientChunkLoadEvent,
    ClientHost, ClientLevelLoadEvent, ClientLevelUnloadEvent, ClientReloadHost,
    ClientResourcesReloadedEvent, ClientSetupContext, ClientSetupEvent, ClientTickPreEvent, Flow,
    Hooks, Host, InteractionKeyMappingTriggeredEvent, LevelHost, PlayerChangedDimensionEvent,
    PlayerLoggedInEvent, PlayerLoggedOutEvent,
    PlayerRespawnedEvent,
    RegisterClientCommandsEvent, RegisterCommandsEvent, RegisterGuiLayersEvent, Registrar,
    RegistrationContext, ServerHost, ServerStoppingEvent, ServerTickEvent, ServerTickPhase,
    SettingChangedEvent, SettingError, SettingKey, SettingSpec, SubmitCustomGeometryEvent,
    GuiLayerPlacement, InputKeyEvent, KeyAction, MouseButtonPreEvent, ScreenInitPostEvent,
};

use controls::ControlsHub;
use easy_place::EasyPlaceHub;
use holo::HoloHub;
use holo_core::{FrameMode, HoloColors, HoloMode, PlacedStyle, TintMode};
use session::{
    HOLO_FLUSH_INTERVAL, HUD_MIN_INTERVAL, Prefs, SAVE_DEBOUNCE_TICKS, Store, holo_sig, update_hud,
};

const MOD_ID: &str = "schem_planner";
const CAT_GENERAL: &str = "schem_planner.settings.general";
const CAT_HUD: &str = "schem_planner.settings.hud";
const CAT_PLANNER: &str = "schem_planner.settings.planner";
const CAT_HOLO: &str = "schem_planner.settings.hologram";
const CAT_AUTO: &str = "schem_planner.settings.auto_place";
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
    hud_compact: OnceLock<SettingKey>,
    layer_scope: OnceLock<SettingKey>,
    range_span: OnceLock<SettingKey>,
    skip_empty_layers: OnceLock<SettingKey>,
    material_sort: OnceLock<SettingKey>,
    holo_mode: OnceLock<SettingKey>,
    holo_placed: OnceLock<SettingKey>,
    holo_tint: OnceLock<SettingKey>,
    holo_frame: OnceLock<SettingKey>,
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
    auto_place_allow: OnceLock<SettingKey>,
    auto_replace_wrong: OnceLock<SettingKey>,
    auto_interval: OnceLock<SettingKey>,
    auto_burst: OnceLock<SettingKey>,
    auto_reach: OnceLock<SettingKey>,
    auto_sound: OnceLock<SettingKey>,
    easy_place_allow: OnceLock<SettingKey>,
    easy_place_default: OnceLock<SettingKey>,
    easy_place_hold: OnceLock<SettingKey>,
    /// Allow Easy Place to set a block that floats, fixing it to the nearest neighbour that can
    /// support it. Off by default: it changes what a click does, so a player opts in.
    easy_place_floating: OnceLock<SettingKey>,
    /// The quick touch bar (A7): whether it shows, which edge it hugs, its vertical offset and
    /// its scale. Every default reproduces 0.6.0's look except the height, which was a bug.
    bar_on: OnceLock<SettingKey>,
    bar_side: OnceLock<SettingKey>,
    bar_top: OnceLock<SettingKey>,
    bar_scale: OnceLock<SettingKey>,
}

pub struct Shared {
    settings: Settings,
    pub store: Mutex<Store>,
    pub holo: HoloHub,
    pub controls: ControlsHub,
    pub easy: EasyPlaceHub,
    /// The create-schematic flow: the wand, the corners and the staged scan.
    pub builds: build::Builds,
    hud_dirty: AtomicBool,
    sidebars_active: AtomicBool,
    auto_active: AtomicBool,
    /// One label width per bar label, measured by the client's own font.
    ///
    /// The bar draws every frame and is tapped from an input hook, and both must lay the pills
    /// out identically (0.6.2). Measuring in both places would either allocate a `Text` per
    /// label per frame or open a second way to derive the number; caching the four answers here
    /// means one measurement, one layout, and no per-frame allocation. A label never changes, so
    /// the cache never needs invalidating; a new font (a language change) is a new width, which
    /// the next measurement overwrites.
    bar_widths: Mutex<[Option<f32>; crate::bar_core::BUTTONS.len()]>,
}

impl Default for Shared {
    fn default() -> Self {
        Self {
            settings: Settings::default(),
            store: Mutex::new(Store::default()),
            holo: HoloHub::default(),
            controls: ControlsHub::default(),
            easy: EasyPlaceHub::default(),
            builds: build::Builds::new(),
            hud_dirty: AtomicBool::new(true),
            sidebars_active: AtomicBool::new(false),
            auto_active: AtomicBool::new(false),
            bar_widths: Mutex::new([None; crate::bar_core::BUTTONS.len()]),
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
    fn is_integrated_owner(&self, host: &dyn ClientHost) -> bool {
        host.local_player().is_some_and(|player| {
            Store::lock(&self.store).integrated_owner == Some(player.uuid())
        })
    }

    fn has_server_placement(&self, host: &dyn ClientHost) -> bool {
        host.has_channel(&holo::payload_id())
            || host.has_channel(&easy_place::payload_id())
            || self.is_integrated_owner(host)
    }

    pub(crate) fn mark_hud_dirty(&self) {
        self.hud_dirty.store(true, Ordering::Relaxed);
    }

    pub(crate) fn wake_auto(&self) {
        self.auto_active.store(true, Ordering::Relaxed);
        self.mark_hud_dirty();
    }

    /// The quick-bar style alone, for the HUD draw callback.
    ///
    /// `draw_bar` is handed a `&dyn ClientHost`, which can read settings but cannot build the
    /// whole `Prefs` (that needs `Host` reads the draw hook may not take on every frame). Three
    /// setting reads a frame is a handful of branches, and it keeps one source of truth: the same
    /// `Prefs::bar` the click hook and the panel use.
    pub fn bar_style(&self, host: &dyn ClientHost) -> crate::bar_core::BarStyle {
        let base: &dyn Host = host;
        self.bar_style_from(base)
    }

    /// The bar's four label widths, measured once with the client's own font.
    ///
    /// Both the draw callback and the tap hook lay the pills out from this, so the painted pill
    /// and the tappable one are the same rectangle by construction rather than by two functions
    /// agreeing (0.6.2). The first caller measures; every later frame reuses the answer, so the
    /// HUD path allocates nothing. Two callers can race on the first frame and measure twice,
    /// which costs nothing and cannot disagree: same font, same labels, same function.
    pub(crate) fn bar_widths(&self, host: &dyn ClientHost) -> [f32; crate::bar_core::BUTTONS.len()] {
        let mut widths = self
            .bar_widths
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let mut out = [0.0; crate::bar_core::BUTTONS.len()];
        for (slot, (cached, button)) in out
            .iter_mut()
            .zip(widths.iter_mut().zip(crate::bar_core::BUTTONS.iter()))
        {
            *slot = *cached.get_or_insert_with(|| {
                host.text_width(&mod_api::Text::literal(button.label)) as f32
            });
        }
        out
    }

    /// The same reader for any `Host`, so `prefs()` and the draw callback cannot disagree.
    fn bar_style_from(&self, host: &dyn Host) -> crate::bar_core::BarStyle {
        let d = crate::bar_core::BarStyle::default();
        let st = &self.settings;
        crate::bar_core::BarStyle {
            on: flag(host, &st.bar_on, d.on),
            side: choice(host, &st.bar_side, d.side).min(1),
            top_offset: number(host, &st.bar_top, f64::from(d.top_offset)).round() as u32,
            scale: number(host, &st.bar_scale, f64::from(d.scale)).round() as u32,
        }
        .clamped()
    }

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
        let auto_interval = number(host, &st.auto_interval, f64::from(d.auto_interval));
        let auto_burst = number(host, &st.auto_burst, f64::from(d.auto_burst));
        let auto_reach = number(host, &st.auto_reach, f64::from(d.auto_reach_tenths) / 10.0);
        Prefs {
            enabled: flag(host, &self.settings.enabled, d.enabled),
            include_fluids: flag(host, &self.settings.include_fluids, d.include_fluids),
            restore_on_join: flag(host, &self.settings.restore_on_join, d.restore_on_join),
            hud_mode: choice(host, &self.settings.hud_mode, d.hud_mode).min(3),
            hud_lines: (lines.round() as usize).clamp(1, 9),
            hud_compact: flag(host, &st.hud_compact, d.hud_compact),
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
            holo_tint: match choice(host, &st.holo_tint, d.holo_tint as u32) {
                0 => TintMode::Models,
                2 => TintMode::Full,
                _ => TintMode::Balanced,
            },
            holo_frame: match choice(host, &st.holo_frame, d.holo_frame as u32) {
                0 => FrameMode::Off,
                2 => FrameMode::Box,
                _ => FrameMode::Layer,
            },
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
            auto_place_allow: flag(host, &st.auto_place_allow, d.auto_place_allow),
            auto_replace_wrong: flag(host, &st.auto_replace_wrong, d.auto_replace_wrong),
            auto_interval: (auto_interval.round() as u32).clamp(
                auto_core::MIN_AUTO_INTERVAL,
                auto_core::MAX_AUTO_INTERVAL,
            ),
            auto_burst: (auto_burst.round() as u32)
                .clamp(auto_core::MIN_AUTO_BURST, auto_core::MAX_AUTO_BURST),
            auto_reach_tenths: ((auto_reach * 10.0).round() as u32)
                .clamp(auto_core::MIN_REACH_TENTHS, auto_core::MAX_REACH_TENTHS),
            auto_sound: flag(host, &st.auto_sound, d.auto_sound),
            easy_place_allow: flag(host, &st.easy_place_allow, d.easy_place_allow),
            easy_place_default: flag(host, &st.easy_place_default, d.easy_place_default),
            easy_place_hold: flag(host, &st.easy_place_hold, d.easy_place_hold),
            easy_place_floating: flag(host, &st.easy_place_floating, d.easy_place_floating),
            // One reader for the bar, shared with the HUD draw callback: two copies of the
            // clamping would eventually disagree about the range.
            bar: self.bar_style_from(host),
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
            &s.hud_compact,
            r.register_setting(
                SettingSpec::toggle(
                    "hud_compact",
                    "schem_planner.settings.hud_compact",
                    d.hud_compact,
                )
                .tooltip("schem_planner.settings.hud_compact.tooltip"),
            ),
        );
        let _ = r.categorize_setting("hud_compact", CAT_HUD);

        // The quick touch bar (A7). Defaults keep 0.6.0's look; the height moved because the old
        // first row sat under the phone's own top buttons.
        remember(
            &s.bar_on,
            r.register_setting(
                SettingSpec::toggle("quick_bar", "schem_planner.settings.quick_bar", true)
                    .tooltip("schem_planner.settings.quick_bar.tooltip"),
            ),
        );
        let _ = r.categorize_setting("quick_bar", CAT_HUD);
        remember(
            &s.bar_side,
            r.register_setting(
                SettingSpec::choice(
                    "quick_bar_side",
                    "schem_planner.settings.quick_bar_side",
                    [
                        "schem_planner.settings.quick_bar_side.left",
                        "schem_planner.settings.quick_bar_side.right",
                    ],
                    0,
                )
                .tooltip("schem_planner.settings.quick_bar_side.tooltip"),
            ),
        );
        let _ = r.categorize_setting("quick_bar_side", CAT_HUD);
        remember(
            &s.bar_top,
            r.register_setting(
                SettingSpec::range(
                    "quick_bar_top",
                    "schem_planner.settings.quick_bar_top",
                    crate::bar_core::MIN_TOP as f64,
                    crate::bar_core::MAX_TOP as f64,
                    4.0,
                    0.0,
                )
                .tooltip("schem_planner.settings.quick_bar_top.tooltip"),
            ),
        );
        let _ = r.categorize_setting("quick_bar_top", CAT_HUD);
        remember(
            &s.bar_scale,
            r.register_setting(
                SettingSpec::range(
                    "quick_bar_scale",
                    "schem_planner.settings.quick_bar_scale",
                    f64::from(crate::bar_core::MIN_SCALE),
                    f64::from(crate::bar_core::MAX_SCALE),
                    5.0,
                    100.0,
                )
                .tooltip("schem_planner.settings.quick_bar_scale.tooltip"),
            ),
        );
        let _ = r.categorize_setting("quick_bar_scale", CAT_HUD);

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
            &s.holo_tint,
            r.register_setting(
                SettingSpec::choice(
                    "holo_tint",
                    "schem_planner.settings.holo_tint",
                    [
                        "schem_planner.settings.holo_tint.models",
                        "schem_planner.settings.holo_tint.balanced",
                        "schem_planner.settings.holo_tint.full",
                    ],
                    d.holo_tint as usize,
                )
                .tooltip("schem_planner.settings.holo_tint.tooltip"),
            ),
        );
        let _ = r.categorize_setting("holo_tint", CAT_HOLO);
        remember(
            &s.holo_frame,
            r.register_setting(
                SettingSpec::choice(
                    "holo_frame",
                    "schem_planner.settings.holo_frame",
                    [
                        "schem_planner.settings.holo_frame.off",
                        "schem_planner.settings.holo_frame.layer",
                        "schem_planner.settings.holo_frame.box",
                    ],
                    d.holo_frame as usize,
                )
                .tooltip("schem_planner.settings.holo_frame.tooltip"),
            ),
        );
        let _ = r.categorize_setting("holo_frame", CAT_HOLO);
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
        remember(
            &s.auto_place_allow,
            r.register_setting(
                SettingSpec::toggle(
                    "auto_place_allow",
                    "schem_planner.settings.auto_place_allow",
                    d.auto_place_allow,
                )
                .tooltip("schem_planner.settings.auto_place_allow.tooltip"),
            ),
        );
        let _ = r.categorize_setting("auto_place_allow", CAT_AUTO);
        remember(
            &s.auto_replace_wrong,
            r.register_setting(
                SettingSpec::toggle(
                    "auto_replace_wrong",
                    "schem_planner.settings.auto_replace_wrong",
                    d.auto_replace_wrong,
                )
                .tooltip("schem_planner.settings.auto_replace_wrong.tooltip"),
            ),
        );
        let _ = r.categorize_setting("auto_replace_wrong", CAT_AUTO);
        remember(
            &s.auto_interval,
            r.register_setting(
                SettingSpec::range(
                    "auto_interval",
                    "schem_planner.settings.auto_interval",
                    f64::from(auto_core::MIN_AUTO_INTERVAL),
                    f64::from(auto_core::MAX_AUTO_INTERVAL),
                    1.0,
                    f64::from(d.auto_interval),
                )
                .tooltip("schem_planner.settings.auto_interval.tooltip"),
            ),
        );
        let _ = r.categorize_setting("auto_interval", CAT_AUTO);
        remember(
            &s.auto_burst,
            r.register_setting(
                SettingSpec::range(
                    "auto_burst",
                    "schem_planner.settings.auto_burst",
                    f64::from(auto_core::MIN_AUTO_BURST),
                    f64::from(auto_core::MAX_AUTO_BURST),
                    1.0,
                    f64::from(d.auto_burst),
                )
                .tooltip("schem_planner.settings.auto_burst.tooltip"),
            ),
        );
        let _ = r.categorize_setting("auto_burst", CAT_AUTO);
        remember(
            &s.auto_reach,
            r.register_setting(
                SettingSpec::range(
                    "auto_reach",
                    "schem_planner.settings.auto_reach",
                    f64::from(auto_core::MIN_REACH_TENTHS) / 10.0,
                    f64::from(auto_core::MAX_REACH_TENTHS) / 10.0,
                    0.5,
                    f64::from(d.auto_reach_tenths) / 10.0,
                )
                .tooltip("schem_planner.settings.auto_reach.tooltip"),
            ),
        );
        let _ = r.categorize_setting("auto_reach", CAT_AUTO);
        remember(
            &s.auto_sound,
            r.register_setting(
                SettingSpec::toggle(
                    "auto_sound",
                    "schem_planner.settings.auto_sound",
                    d.auto_sound,
                )
                .tooltip("schem_planner.settings.auto_sound.tooltip"),
            ),
        );
        let _ = r.categorize_setting("auto_sound", CAT_AUTO);
        remember(
            &s.easy_place_allow,
            r.register_setting(
                SettingSpec::toggle(
                    "easy_place_allow",
                    "schem_planner.settings.easy_place_allow",
                    d.easy_place_allow,
                )
                .tooltip("schem_planner.settings.easy_place_allow.tooltip"),
            ),
        );
        let _ = r.categorize_setting("easy_place_allow", CAT_AUTO);
        remember(
            &s.easy_place_default,
            r.register_setting(
                SettingSpec::toggle(
                    "easy_place_default",
                    "schem_planner.settings.easy_place_default",
                    d.easy_place_default,
                )
                .tooltip("schem_planner.settings.easy_place_default.tooltip"),
            ),
        );
        let _ = r.categorize_setting("easy_place_default", CAT_AUTO);
        remember(
            &s.easy_place_hold,
            r.register_setting(
                SettingSpec::toggle(
                    "easy_place_hold",
                    "schem_planner.settings.easy_place_hold",
                    d.easy_place_hold,
                )
                .tooltip("schem_planner.settings.easy_place_hold.tooltip"),
            ),
        );
        let _ = r.categorize_setting("easy_place_hold", CAT_AUTO);
        remember(
            &s.easy_place_floating,
            r.register_setting(
                SettingSpec::toggle(
                    "easy_place_floating",
                    "schem_planner.settings.easy_place_floating",
                    d.easy_place_floating,
                )
                .tooltip("schem_planner.settings.easy_place_floating.tooltip"),
            ),
        );
        let _ = r.categorize_setting("easy_place_floating", CAT_AUTO);

        self.shared.holo.register_payload(r);
        self.shared.controls.register(r, &self.shared);
        self.shared.easy.register(r, &self.shared);
    }

    // ANCHOR: client hooks -----------------------------------------------------
    fn client_setup(&self, ctx: &mut dyn ClientSetupContext, _: &mut ClientSetupEvent) {
        self.shared.holo.client_setup(ctx);
        self.shared.controls.client_setup(ctx);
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
        self.shared.controls.level_unload();
        self.shared.easy.level_unload();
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
        // The selection scan reads blocks the client already holds, a few hundred a tick, so it
        // runs before the hologram's own tick and never inside a store lock.
        self.shared.builds.tick(&mut *host);
        self.shared.easy.client_tick();
        self.shared.holo.tick(&self.shared, host);
        self.shared.controls.tick(host);
    }

    fn interaction_key_mapping_triggered(
        &self,
        host: &mut dyn ClientHost,
        ev: &mut InteractionKeyMappingTriggeredEvent,
    ) -> Flow {
        // The wand runs first: a player mid-selection tapping a corner must not have the tap
        // eaten by Easy Place's "place the missing block here" path. A press the wand takes is
        // cancelled here and never reaches Easy Place, which keeps its own behaviour unchanged for
        // every player not holding a stick.
        if self.shared.builds.use_press(host, ev) {
            // Cancelling the main hand ends the click before the use packet is sent, and the
            // false swing keeps a one-block tap from swinging at a corner block all the way across
            // a build. This is the same cancellation Easy Place performs on a successful send.
            ev.swing_hand = false;
            return Flow::Cancel;
        }
        self.shared.easy.interaction_use(&self.shared, host, ev)
    }

    fn register_client_commands(&self, _: &mut dyn ClientHost, ev: &mut RegisterClientCommandsEvent<'_>) {
        self.shared.holo.register_client_commands(&self.shared, ev);
        self.shared.controls.register_client_commands(ev);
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
            if player.is_singleplayer_owner(host) {
                Store::lock(&self.shared.store).integrated_owner = Some(player.uuid());
            }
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
        let stopped = {
            let mut store = Store::lock(&self.shared.store);
            store.sessions.get_mut(&ev.player).and_then(|s| s.stop_auto())
        };
        if let Some(mine) = stopped
            && let Some(player) = host.player(ev.player)
        {
            auto_place::clear_mining_host(host, player, mine);
        }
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
        // Respawning moves the player to their spawn point (new body): never keep placing from the
        // pre-death opt-in; require an explicit `/schem auto on` again.
        let (stopped, mine) = {
            let mut store = Store::lock(&self.shared.store);
            if let Some(s) = store.sessions.get_mut(&ev.player) {
                let was_active = s.auto.enabled || s.auto.pause.is_some() || s.auto.mining.is_some();
                let mine = s.stop_auto();
                (was_active, mine)
            } else {
                (false, None)
            }
        };
        if stopped {
            self.shared.mark_hud_dirty();
        }
        if let Some(mine) = mine
            && let Some(player) = host.player(ev.player)
        {
            auto_place::clear_mining_host(host, player, mine);
        }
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
        if store.integrated_owner == Some(ev.player) {
            store.integrated_owner = None;
        }
        let (had_sidebar, mine) = store
            .sessions
            .get_mut(&ev.player)
            .map_or((false, None), |s| {
                let mine = s.auto.mining.take().or_else(|| s.take_orphan_mine());
                (s.sidebar_shown, mine)
            });
        store.sessions.remove(&ev.player);
        let now = store.tick;
        store.ensure_saved_loaded(host);
        store.mark_saved(ev.player, now);
        let _ = store.flush_saved(host);
        drop(store);
        if let (Some(player), Some(mine)) = (host.player(ev.player), mine) {
            auto_place::clear_mining_host(host, player, mine);
        }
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
        let players = if enabled
            || self.shared.sidebars_active.load(Ordering::Relaxed)
            || self.shared.auto_active.load(Ordering::Relaxed)
        {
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
            self.shared.auto_active.store(false, Ordering::Relaxed);
            let mut holo_offline = Vec::new();
            let mut stopped_mines = Vec::new();
            for p in players {
                if let Some(s) = store.sessions.get_mut(&p.uuid()) {
                    if let Some(mine) = s.stop_auto() {
                        stopped_mines.push((p, mine));
                    }
                    if let Some(mine) = s.take_orphan_mine() {
                        stopped_mines.push((p, mine));
                    }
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
            for (p, mine) in stopped_mines {
                auto_place::clear_mining_host(host, p, mine);
            }
            for (p, dim) in holo_offline {
                self.shared.holo.send_cleared(&self.shared, host, p, dim);
            }
            return;
        }
        if store.sessions.is_empty() {
            self.shared.auto_active.store(false, Ordering::Relaxed);
            return;
        }

        // Auto-placer work is collected first so an enabled placer never starves behind the HUD /
        // hologram idle fast path. Every `auto_place::run` call happens after `store` is dropped.
        let mut auto_due = Vec::new();
        let mut stopped_mines = Vec::new();
        let mut any_auto = false;
        if !prefs.auto_place_allow {
            for &p in &players {
                if let Some(s) = store.sessions.get_mut(&p.uuid())
                    && let Some(mine) = s.stop_auto()
                {
                    stopped_mines.push((p, mine));
                }
            }
        }

        let dirty = self.shared.hud_dirty.swap(false, Ordering::Relaxed);
        let periodic = now.is_multiple_of(HUD_MIN_INTERVAL);
        let refresh_inv = now.is_multiple_of(INVENTORY_REFRESH_TICKS);
        let flush_holo = now.is_multiple_of(HOLO_FLUSH_INTERVAL);
        let mut any_sidebar = false;
        let mut holo_players = Vec::new();
        for p in players {
            let uuid = p.uuid();
            let Some(session) = store.sessions.get_mut(&uuid) else {
                continue;
            };
            if let Some(mine) = session.take_orphan_mine() {
                stopped_mines.push((p, mine));
            }
            if session.auto.enabled && prefs.auto_place_allow {
                any_auto = true;
                if session.auto.due(now, prefs.auto_interval) || session.auto.mining.is_some() {
                    auto_due.push(p);
                }
            }
            if refresh_inv && session.effective_hud(prefs) != 0 {
                session.inv_dirty = true;
            }
            if dirty || periodic {
                update_hud(host, p, session, prefs, now, false);
            }
            any_sidebar |= session.sidebar_shown;
            if flush_holo || session.holo_fast_flush() {
                let sig = holo_sig(&session.holo_sync(prefs));
                if session.holo_pending() || session.last_holo_sig != Some(sig) {
                    holo_players.push(p);
                }
            }
        }
        self.shared
            .sidebars_active
            .store(any_sidebar, Ordering::Relaxed);
        self.shared.auto_active.store(any_auto, Ordering::Relaxed);
        drop(store);
        for (p, mine) in stopped_mines {
            auto_place::clear_mining_host(host, p, mine);
        }
        for p in auto_due {
            auto_place::run(&self.shared, host, p, now, false);
        }
        for p in holo_players {
            self.shared
                .holo
                .sync_player(&self.shared, host, p, prefs, false);
        }
    }

    fn server_stopping(&self, host: &mut dyn ServerHost, _: &mut ServerStoppingEvent) {
        let mut store = Store::lock(&self.shared.store);
        store.integrated_owner = None;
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
        let mines: Vec<(u128, crate::auto_core::MineTarget)> = store
            .sessions
            .iter_mut()
            .filter_map(|(&uuid, s)| s.auto.mining.take().map(|m| (uuid, m)))
            .collect();
        store.sessions.clear();
        let _ = store.flush_saved(host);
        drop(store);
        for (uuid, mine) in mines {
            if let Some(p) = host.player(uuid) {
                auto_place::clear_mining_host(host, p, mine);
            }
        }
        self.shared.sidebars_active.store(false, Ordering::Relaxed);
        self.shared.auto_active.store(false, Ordering::Relaxed);
    }

    fn setting_changed(&self, host: &dyn Host, ev: &mut SettingChangedEvent<'_>) {
        let prefs = self.shared.prefs(host);
        if ev.key.starts_with("holo_") {
            self.shared.holo.invalidate_settings();
        }
        let mut store = Store::lock(&self.shared.store);
        for session in store.sessions.values_mut() {
            if !prefs.enabled || !prefs.auto_place_allow {
                session.stop_auto_readonly();
            }
            if !prefs.enabled || !prefs.easy_place_allow {
                // Policy-off clears per-session overrides back to `None`, so re-enabling follows the
                // configured `easy_place_default` / `easy_place_hold` instead of resurrecting stale
                // state. `holo_sig` covers `easy_on` / `easy_hold` / `easy_reach`, so the next flush
                // updates clients in place without rebuilding hologram geometry.
                session.easy.enabled_override = None;
                session.easy.hold_override = None;
                session.easy.last_req_tick = None;
                session.easy.notice = None;
            }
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

    /// `M` opens the dashboard, wherever the player is: in a world or on a server, because the
    /// screen is the client's own (`mod_screen_open`) and nothing about it reaches the network.
    fn input_key(&self, host: &mut dyn ClientHost, event: &mut InputKeyEvent<'_>) {
        if event.action != KeyAction::Press {
            return;
        }
        // The physical key under the binding, so a translation or a layout cannot move it.
        let on = self
            .shared
            .settings
            .enabled
            .get()
            .is_none_or(|&key| host.setting_bool(key).unwrap_or(true));
        if !on {
            return;
        }
        // `M` is the dashboard; `N` is the materials list, because a builder checking what is
        // still missing should not have to walk through the job list first. Both are the client's
        // own screens and neither sends anything to the server.
        //
        // Every other key is left alone. This used to be an `else`, so `E`, `T`, `F3`, space and
        // each movement key all opened the dashboard: one missing arm and the mod ate the
        // keyboard. `N` is deliberately *not* the auto-placer's default binding, which is `N` in
        // the Controls list; that list moves to `J` so the two cannot both claim the key.
        let screen = match event.key {
            "key.keyboard.m" => ui_screen::SCREEN_ID,
            "key.keyboard.n" => ui_materials_screen::SCREEN_ID,
            _ => return,
        };
        // Never over another screen: a player typing in chat or in a container keeps their screen.
        if host.screen_widgets().is_some() {
            return;
        }
        // No cancellation field on this event: opening the screen is the whole job, and the game
        // still sees the key, which is what a normal `M` binding does anyway.
        host.mod_screen_open(screen);
    }

    /// The dashboard: one custom widget that paints the whole panel and takes its own presses.
    ///
    /// Nothing is drawn here. The widget owns every pixel, which is what lets the screen look
    /// like this mod rather than like the launcher's default button art.
    fn screen_init_post(&self, host: &dyn ClientHost, event: &mut ScreenInitPostEvent<'_>) {
        match event.screen.mod_screen {
            Some(ui_screen::SCREEN_ID) => {
                ui_screen::mount(&self.shared, event.screen, event.widgets)
            }
            // The materials grid is its own screen because it needs the store to read counts and
            // the player's inventory for carried amounts; the dashboard does not.
            Some(ui_materials_screen::SCREEN_ID) => {
                ui_materials_screen::mount(&self.shared, host, event.screen, event.widgets)
            }
            // The picker is the panel's answer to `/schem load`: the same files, tapped instead of
            // typed. It reads the folder directly, so it works on a server without this mod.
            Some(ui_files_screen::SCREEN_ID) => {
                ui_files_screen::mount(&self.shared, host, event.screen, event.widgets)
            }
            _ => {}
        }
    }

    /// The touch bar: registered once at client startup, above the hotbar so it never sits under
    /// the player's own controls. Tapping a pill is handled in `mouse_button_pre`.
    fn register_gui_layers(&self, _: &RegistrationContext, event: &mut RegisterGuiLayersEvent<'_>) {
        // The draw callback is handed a `ClientHost`, not this mod, so it captures the shared
        // settings table and reads the bar's four settings through it.
        let shared = Arc::clone(&self.shared);
        event.layers.register(
            BAR_LAYER_ID.to_owned(),
            GuiLayerPlacement::Above("minecraft:hotbar".to_owned()),
            Box::new(move |host, draw| {
                let style = shared.bar_style(host);
                let widths = shared.bar_widths(host);
                draw_bar(style, &widths, draw);
            }),
        );
    }

    /// A press on a pill runs that pill's command and stops the press, so it never becomes a
    /// world click behind the bar.
    ///
    /// The bar is drawn at GUI-pixel coordinates, and this hook reports the pointer in the same
    /// space, so the two agree without a scale conversion here.
    ///
    /// Phones: a tap during play never becomes a window `MouseEvent`. Direct touch turning
    /// (`mobile_controls::android_virtual_touch`) moves the camera and the virtual cursor and
    /// reaches this hook not at all, and the virtual buttons dispatch a click only while a
    /// screen is open (`android_virtual_mouse_clicks`, `if !in_menu { return; }`). The bar is
    /// therefore a keyboard-and-mouse surface: on a phone the panel it stands for is opened the
    /// touch way — a Touch Controls button bound to this mod's `open_panel` mapping
    /// (`schem_planner.keys.category` in Controls), which the game routes through
    /// `mod_mappings_button` to `consume_click`, and the panel's own cards are tapped inside
    /// the screen, where `android_menu_touch` does synthesize the `MouseEvent` this hook needs.
    fn mouse_button_pre(&self, host: &mut dyn ClientHost, event: &mut MouseButtonPreEvent) -> Flow {
        // Left button only (0); the bar has no right-click actions.
        if event.button != 0 {
            return Flow::Continue;
        }
        // A bar the player turned off takes no taps: the pills are gone, so nothing may act.
        let style = self.shared.prefs(host).bar;
        if !style.on {
            return Flow::Continue;
        }
        // The click hook has no `DrawContext`, so the GUI width comes from the window and the
        // applied GUI scale (`Window.getGuiScaledWidth`). `draw_bar` reads `DrawContext::size`,
        // which is the renderer's `HudBatch` width — `GuiSize` rounds the framebuffer by GUI
        // scale with `ceil` already, so this repeats the same rounding and the two agree.
        let gui = host.window_size().and_then(|[w, h]| {
            let scale = host.gui_scale()?.max(1);
            let s = f64::from(scale);
            Some((
                (w as f64 / s).ceil() as f32,
                (h as f64 / s).ceil() as f32,
            ))
        });
        let (gui_w, gui_h) = gui.unwrap_or((360.0, 240.0));
        let [x, y] = host.cursor();
        // `draw_bar` lays the pills out from these same widths, so the rectangles tested here
        // are the rectangles painted there.
        let widths = self.shared.bar_widths(host);
        let pills =
            bar_core::layout_styled(style, gui_w, gui_h, |label| bar_core::width_of(&widths, label));
        let Some(pill) = bar_core::hit(&pills, x, y) else {
            return Flow::Continue;
        };
        if !event.pressed {
            // The release inside a pill is swallowed too, so the press's release cannot reach a
            // slot or the world behind the bar.
            event.cancelled = true;
            return Flow::Cancel;
        }
        let line = bar_core::line_for(pill.command);
        // `send_chat` with a leading slash runs the command through the client's dispatcher, which
        // is why the bar works on a server that has never heard of this mod.
        if host.send_chat(&line).is_ok() {
            event.cancelled = true;
            return Flow::Cancel;
        }
        Flow::Continue
    }
}

/// Draws the bar: one glass pill per command, labelled as the game measures the text so a narrow
/// phone cannot clip a label into the next pill.
///
/// The style comes from the player's settings, so the bar can be hidden, moved to the right edge,
/// pushed down or scaled — and every default keeps 0.6.0's look apart from the vertical start,
/// which used to sit under the phone's own top buttons.
///
/// `widths` are `Shared::bar_widths`'s answers — the client's own measurement of each label,
/// taken once. The tap handler in `mouse_button_pre` has no `DrawContext`, so painting from
/// `DrawContext::text_width` while tapping from `ClientHost::text_width` meant the painted pill
/// could be a pixel wider than the one a tap tested (0.6.2). Both paths now lay out from this
/// one array, so the painted and tappable rectangles are equal by construction.
pub(crate) fn draw_bar(
    style: crate::bar_core::BarStyle,
    widths: &[f32; crate::bar_core::BUTTONS.len()],
    draw: &mut dyn mod_api::DrawContext,
) {
    if !style.on {
        return;
    }
    let style = style.clamped();
    let measure = |label: &str| crate::bar_core::width_of(widths, label);
    let factor = style.factor();
    let pad = bar_core::PAD * factor;
    let [w, h] = draw.size();
    for pill in bar_core::layout_styled(style, w, h, measure) {
        let [x, y, pw, ph] = pill.rect;
        // A dark, mostly-opaque plate so the label stays readable over any terrain.
        draw.fill([x, y, pw, ph], 0xB0_10_18_24);
        // A one-pixel lighter edge, drawn as four thin fills to stay on the stable surface.
        let edge = 0xFF_4A_6A_8A;
        draw.fill([x, y, pw, 1.0], edge);
        draw.fill([x, y + ph - 1.0, pw, 1.0], edge);
        draw.fill([x, y, 1.0, ph], edge);
        draw.fill([x + pw - 1.0, y, 1.0, ph], edge);
        draw.text(
            pill.label,
            [x + pad, y + (ph - 8.0 * factor) / 2.0],
            0xFF_FF_FF_FF,
            true,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_prefs_fit_phone_sidebar_budget() {
        let p = Prefs::default();
        assert!(p.enabled);
        assert_eq!(p.hud_lines, 4, "phone default: four top-needed item rows");
        // Title + up to 5 status lines + 9 material rows <= 15 vanilla sidebar slots.
        assert!(5 + p.hud_lines <= 15);
        assert!((2..=16).contains(&p.range_span));
        assert_eq!(p.holo_mode, HoloMode::Layer);
        assert_eq!(p.holo_placed, PlacedStyle::Hidden);
        assert_eq!(p.holo_tint, TintMode::Balanced);
        assert_eq!(p.holo_frame, FrameMode::Layer);
        assert!(p.hud_compact);
        // Auto-place permission gate is configurable, but every player's `AutoState` starts OFF.
        assert!(!crate::auto_core::AutoState::default().enabled);
        assert!(p.auto_replace_wrong);
        assert!(p.easy_place_allow);
        assert!(p.easy_place_default, "Easy Place starts ON out of the box (v0.3.6)");
        assert!(p.easy_place_hold);
        let easy = crate::easy_core::EasyState::default();
        assert!(easy.effective(p.easy_place_allow, p.easy_place_default));
        assert!(!easy.effective(false, p.easy_place_default));
        assert!(easy.hold(p.easy_place_hold));
        assert!((1..=20).contains(&p.auto_interval));
        assert!((1..=4).contains(&p.auto_burst));
        assert!((20..=50).contains(&p.auto_reach_tenths));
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

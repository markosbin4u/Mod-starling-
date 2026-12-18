//! Litematica-style translucent block-state hologram, verifier face overlays and placement guides.
//!
//! Server side: one `.optional()` typed `schem_planner:holo` snapshot per player carrying only the
//! file name + FNV-1a hash, transform, layer/display state and a bounded coalesced edit batch.
//! Client side: reads the matching file from its own `config/schematics/` once per `load_id`,
//! resolves `BlockState` handles and `RenderAssets::block_state_model` handles outside the render
//! hot path, extracts `16³` section batches on the main thread under [`TickBudget`], and submits
//! only prebuilt `ModelInstance` / `WorldQuad` / `WorldLine` slices under [`DrawBudget`].
//!
//! Read-only on both sides: never writes blocks, never sends world-changing packets, performs no
//! per-tick file I/O and no full-volume scans.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use mod_api::{
    ClientHost, ClientReloadHost, ClientSetupContext, Command, CommandArgumentValue,
    CommandInvocation, Host,
    HostBlockStates, LevelRef, LightCoords, LightLayer, ModelInstance, ModelRef, PayloadId,
    PlayerRef, RegisterClientCommandsEvent, Registrar, RenderAssets, ServerHost,
    SubmitCustomGeometryEvent, Text, ToClient, WorldDepth, WorldDrawContext, WorldLine, WorldQuad,
};
use schem_core::formats;
use schem_core::placement::{LayerMode, Placement};
use schem_core::transform::{Mirror, Rotation};
use schem_core::plan::DEFAULT_MAX_UNPACKED;
use schem_core::schematic::BlockState as SchemState;
use schem_core::verify;

use crate::holo_core::{
    ActualFacts, CellVis, DrawBudget, FACE_OFFSETS, FrameMode, HoloMode, HoloSync, IndexedCell,
    OVERLAY_EPS, PlacedStyle, SectionPlan, TickBudget, TintMode, box_edges, classify_facts,
    cull_pair, draws_status_overlay, face_corners, fnv1a64, for_each_dirty_section, layer_edges,
    model_alpha_pct, origin_axes, refine_verify, section_dist2, section_key, section_origin,
    status_overlay_argb, tint_shell_faces, with_alpha,
};
use crate::session::{
    Prefs, Session, Store, TargetState, holo_sig, list_files, read_schematic_file, schematics_dir,
    short_dim,
};
use crate::text::{
    AQUA, GOLD, GRAY, GREEN, RED, WHITE, YELLOW, colored, copy_button, frame_mode_label, heading,
    layer_label,
    row, run_button, s, tint_mode_label, tr0, tr1, tr2, tr4, tr5, tr6,
};
use crate::{MOD_ID, Shared};

pub const HOLO_CHANNEL: &str = "schem_planner:holo";
pub const HOLO_WIRE_VERSION: &str = "3";
/// Hard ceiling on live world reads for a single `16³` section when it is the first built in a tick.
pub const MAX_SECTION_READS: usize = 8_192;
/// Hard ceiling on detailed cell classifications inside one section build.
pub const MAX_SECTION_DETAILS: usize = 4_096;
/// Never retain more than this many explicit dirty keys before falling back to an epoch bump.
pub const MAX_DIRTY_KEYS: usize = 512;
/// Remote clients rebuild predicted edits immediately on `client_block_changed`; when the server's
/// coalesced `HoloSync.dirty` echo arrives within this window (1.5 s >= 4t flush + ack latency),
/// do not rebuild the same section a second time. Any authoritative correction fires
/// `client_block_changed(predicted = false)` and re-marks locally. Integrated servers never fire
/// `client_block_changed`, so their `HoloSync.dirty` path is never suppressed.
pub const ECHO_SUPPRESS_TICKS: u64 = 30;
/// Hard cap on per-section local-edit tracking entries (pruned with resident sections).
pub const MAX_LOCAL_TRACK: usize = 128;
/// Re-check one nearby cached section every `REVALIDATE_INTERVAL` client ticks (2 s) if older than 10 s.
pub const REVALIDATE_INTERVAL: u64 = 40;
pub const REVALIDATE_AGE: u64 = 200;
/// Extra-block probes inside region air boxes are limited to this radius so huge hollow bounds
/// stay cheap on phones; wanted ghost cells always use the full radius.
pub const MAX_EXTRA_RADIUS: u32 = 64;

const BOX_ARGB: u32 = 0xC0FF_FFFF;
const LAYER_ARGB: u32 = 0xD8FF_D24A;
const AXIS_ARGB: [u32; 3] = [0xE0FF_5555, 0xE055_FF55, 0xE055_99FF];

pub fn payload_id() -> PayloadId {
    PayloadId(HOLO_CHANNEL.into())
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Owns the frozen typed send token and the client's main-thread section cache.
#[derive(Default)]
pub struct HoloHub {
    token: OnceLock<ToClient<HoloSync>>,
    client: Arc<Mutex<ClientHolo>>,
}

impl HoloHub {
    /// Scoped read of the client cache; callers drop any returned copy before host sends / writes.
    pub(crate) fn with_client<R>(&self, f: impl FnOnce(&ClientHolo) -> R) -> R {
        f(&lock(&self.client))
    }

    pub fn register_payload(&self, r: &mut dyn Registrar) {
        let mut handlers = r.payload_handlers();
        let mut payloads = handlers.registrar(HOLO_WIRE_VERSION).optional();
        let inbox = Arc::clone(&self.client);
        let token = payloads.play_to_client_typed::<HoloSync>(
            payload_id(),
            move |msg, _cx| {
                // A peer with a mismatched build must never trigger a client error toast: decode
                // is already schema-checked by `Wire`; out-of-range semantic values are ignored.
                if msg.valid() {
                    lock(&inbox).apply_sync(msg);
                }
                Ok(())
            },
        );
        let _ = self.token.set(token);
    }

    pub fn send(&self, host: &mut dyn ServerHost, player: PlayerRef, msg: &HoloSync) -> bool {
        if !msg.valid() {
            return false;
        }
        self.token
            .get()
            .is_some_and(|token| token.send(host, player, msg).is_ok())
    }

    /// Send a player's current snapshot if display/geometry changed or edits are queued.
    /// Never holds `Store`'s mutex while calling `ToClient::send` (`&mut dyn ServerHost`).
    pub fn sync_player(
        &self,
        shared: &Shared,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        prefs: Prefs,
        force: bool,
    ) {
        if self.token.get().is_none() {
            return;
        }
        let uuid = player.uuid();
        let snapshot = {
            let store = Store::lock(&shared.store);
            let now = store.tick;
            let Some(session) = store.sessions.get(&uuid) else {
                return;
            };
            let msg = session.holo_sync(prefs);
            let changed = session.last_holo_sig != Some(holo_sig(&msg));
            let elapsed = now.saturating_sub(session.last_holo_flush_tick);
            let fast = session.holo_fast_flush();
            let due = force
                || (fast && elapsed >= 1)
                || elapsed >= crate::session::HOLO_FLUSH_INTERVAL;
            if !due || (!changed && !session.holo_pending()) {
                return;
            }
            (now, msg)
        };
        if self.send(host, player, &snapshot.1) {
            let mut store = Store::lock(&shared.store);
            if let Some(session) = store.sessions.get_mut(&uuid) {
                session.commit_holo_sent(&snapshot.1, snapshot.0);
            }
        } else {
            let mut store = Store::lock(&shared.store);
            if let Some(session) = store.sessions.get_mut(&uuid) {
                // Back off a peer without the channel (e.g. vanilla client) without dropping edits.
                session.last_holo_flush_tick = snapshot.0;
            }
        }
    }

    pub fn send_cleared(
        &self,
        shared: &Shared,
        host: &mut dyn ServerHost,
        player: PlayerRef,
        dimension: String,
    ) {
        if self.token.get().is_none() {
            return;
        }
        let (now, refresh) = {
            let store = Store::lock(&shared.store);
            (store.tick, store.next_load_id)
        };
        let msg = HoloSync::cleared(dimension, refresh);
        if self.send(host, player, &msg) {
            let mut store = Store::lock(&shared.store);
            if let Some(session) = store.sessions.get_mut(&player.uuid()) {
                // `None` marks "client has no active hologram" so a disabled mod does not
                // re-send `cleared` every 4 ticks; re-enabling sees `None != active_sig`.
                session.last_holo_sig = None;
                session.holo_full = false;
                session.holo_dirty.clear();
                session.holo_chunks.clear();
                session.last_holo_flush_tick = now;
            }
        }
    }

    pub fn client_setup(&self, ctx: &mut dyn ClientSetupContext) {
        let dir = ctx.config_dir().to_path_buf();
        let mut st = lock(&self.client);
        st.setup_done = true;
        st.config_dir = Some(dir);
        st.resolve_models(ctx.render_assets());
    }

    pub fn resources_reloaded(&self, ctx: &dyn ClientReloadHost) {
        let mut st = lock(&self.client);
        for slot in &mut st.slots {
            slot.model = None;
        }
        st.resolve_models(ctx.render_assets());
        st.bump_epoch();
    }

    pub fn level_load(&self, dimension: &str) {
        lock(&self.client).level_load(dimension);
    }

    pub fn level_unload(&self, dimension: &str) {
        lock(&self.client).level_unload(dimension);
    }

    pub fn client_block_changed(&self, dimension: &str, pos: [i32; 3]) {
        lock(&self.client).mark_local_pos(dimension, pos);
    }

    pub fn client_chunk_load(&self, dimension: &str, chunk: [i32; 2]) {
        lock(&self.client).mark_chunk(dimension, chunk);
    }

    pub fn tick(&self, shared: &Shared, host: &mut dyn ClientHost) {
        let prefs = shared.prefs(host);
        let mut st = lock(&self.client);
        st.tick(host, prefs);
    }

    pub fn invalidate_settings(&self) {
        lock(&self.client).bump_epoch();
    }

    pub fn submit(&self, host: &dyn ClientHost, ev: &mut SubmitCustomGeometryEvent<'_>) {
        let mut st = lock(&self.client);
        st.submit(host, ev.view.camera_position(), host.dimension(), ev.view.sections, ev.draw);
    }

    pub fn register_client_commands(
        &self,
        shared: &Arc<crate::Shared>,
        ev: &mut RegisterClientCommandsEvent<'_>,
    ) {
        for (usage, reload, clear) in [
            ("schemholo", false, false),
            ("schemholo reload", true, false),
            ("schemholo clear", false, true),
        ] {
            let client = Arc::clone(&self.client);
            ev.commands.push(Command::new(usage).executes_client(move |host, _| {
                client_command(&client, host, reload, clear)
            }));
        }
        // A build kept on the client alone, for servers that do not run this mod. Display only.
        for (usage, action) in [
            // `/schemlocal` alone lists the files as buttons, so nobody has to know a path or
            // type a name: they tap the file they want.
            ("schemlocal", "list"),
            ("schemlocal load <file:string>", "load"),
            ("schemlocal layer [where:string]", "layer"),
            ("schemlocal pos <x:integer> <y:integer> <z:integer>", "pos"),
            ("schemlocal rotate", "rotate"),
            ("schemlocal mirror", "mirror"),
            ("schemlocal off", "off"),
        ] {
            let client = Arc::clone(&self.client);
            ev.commands.push(Command::new(usage).executes_client(move |host, cmd| {
                client_local(&client, host, action, cmd)
            }));
        }
        // Building a new schematic from the world. Client-side like `/schemlocal`, because the
        // blocks are read where the player is standing and the file is written to their own
        // config folder: a server that does not run this mod can still be built in.
        {
            for (usage, cancel) in [("schem create", false), ("schem create cancel", true)] {
                let shared = Arc::clone(shared);
                ev.commands.push(Command::new(usage).executes_client(move |host, _| {
                    Some(crate::build::command(&shared, host, cancel))
                }));
            }
        }
        {
            let shared = Arc::clone(shared);
            ev.commands.push(Command::new("schem create corner").executes_client(move |host, _| {
                Some(crate::build::pick_corner(&shared, host))
            }));
        }
        // The panel's Load row opens the picker; this is what its chat button falls back to.
        ev.commands.push(Command::new("schem files").executes_client(|host, _| {
            let _ = host.mod_screen_open(crate::ui_files_screen::SCREEN_ID);
            Some(1)
        }));
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrameStats {
    pub sections: usize,
    pub models: usize,
    pub quads: usize,
    pub lines: usize,
    pub truncated: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadFailure {
    MissingFile,
    HashMismatch,
    Parse(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlotInfo {
    pub target: TargetState,
    pub model: Option<ModelRef>,
    pub opaque_cube: bool,
    pub emission: u8,
}

/// Everything that changes already-extracted section contents without re-reading the file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SectionKey {
    pub epoch: u64,
    pub layer: LayerMode,
    pub mode: HoloMode,
    pub placed: PlacedStyle,
    pub tint: TintMode,
    pub alpha: u32,
    pub prefs_sig: u64,
}

pub struct SectionBatch {
    pub model: ModelRef,
    pub instances: Vec<ModelInstance>,
}

pub struct CachedSection {
    pub key: SectionKey,
    pub built_tick: u64,
    pub batches: Vec<SectionBatch>,
    pub quads: Vec<WorldQuad>,
}

#[cfg(test)]
impl CachedSection {
    pub fn empty(key: SectionKey, built_tick: u64) -> Self {
        Self {
            key,
            built_tick,
            batches: Vec::new(),
            quads: Vec::new(),
        }
    }
}

/// What a player asked for on a server without this mod: a file from their own
/// `config/schematics/`, an origin, a rotation and a layer, kept on the client only.
///
/// This is a **view**, never an edit. It exists so a lone player on a vanilla server can still see
/// the ghost build and place blocks by hand; every path that writes (auto-place, Easy Place) stays
/// closed because there is no channel and no server half.
#[derive(Clone, Debug)]
pub struct LocalWant {
    pub file_name: String,
    pub origin: [i32; 3],
    pub rotation: u8,
    pub mirror: u8,
    pub layer_kind: u8,
    pub layer_a: i32,
    pub layer_b: i32,
    /// Bumped on every change, so a re-aim rebuilds the geometry.
    pub revision: u32,
    /// The size + mtime of the file when it was loaded, so a plain tick costs one `stat` and
    /// the file is only hashed again when it actually changed on disk.
    pub stamp: Option<(u64, u64)>,
    /// Hash of the file's bytes, so a cached geometry is invalidated when the file is edited.
    pub source_hash: u64,
}

impl LocalWant {
    /// The snapshot this want describes, built here instead of arriving from a server.
    ///
    /// Only the fields that decide *what is drawn* are filled: Easy Place is forced off, because
    /// nothing on this side can answer a placement request.
    pub fn snapshot(&self, dimension: &str, prefs: Prefs) -> HoloSync {
        HoloSync {
            active: true,
            file_name: self.file_name.clone(),
            dimension: dimension.to_string(),
            source_hash: self.source_hash,
            load_id: self.revision.max(1),
            origin: self.origin,
            rotation: self.rotation,
            mirror: self.mirror,
            layer_kind: self.layer_kind,
            layer_a: self.layer_a,
            layer_b: self.layer_b,
            holo_mode: if self.layer_kind != 0 && prefs.holo_mode == HoloMode::All {
                HoloMode::Layer as u8
            } else {
                prefs.holo_mode as u8
            },
            placed_mode: prefs.holo_placed as u8,
            tint_mode: prefs.holo_tint as u8,
            frame_mode: prefs.holo_frame as u8,
            // No channel means no request can ever be answered: keep the hand vanilla.
            easy_on: false,
            easy_hold: false,
            easy_floating: false,
            easy_reach: prefs.auto_reach_tenths as u8,
            focus_y: self.layer_a,
            alpha_override: 0,
            radius_override: 0,
            refresh: self.revision.max(1),
            full: true,
            dirty: Vec::new(),
            chunks: Vec::new(),
        }
    }
}

pub struct ClientHolo {
    pub sync: Option<HoloSync>,
    pub loaded_geom: Option<HoloSync>,
    pub failed: Option<(HoloSync, LoadFailure, String, bool)>,
    pub placement: Option<Placement>,
    pub index: Option<SectionPlan>,
    pub slots: Vec<SlotInfo>,
    pub models_ready: bool,
    pub setup_done: bool,
    pub config_dir: Option<PathBuf>,
    pub active_level: Option<String>,
    /// A placement the player loaded **on the client alone**, for servers that do not run the mod.
    /// It is display only: nothing here is ever sent, and no block is ever written.
    pub local_want: Option<LocalWant>,
    pub sections: BTreeMap<[i32; 3], CachedSection>,
    pub dirty: BTreeSet<[i32; 3]>,
    /// Cached sections marked by a local client block change, awaiting their local rebuild.
    pub local_pending: BTreeMap<[i32; 3], u64>,
    /// Locally rebuilt sections (`sec -> rebuild tick`) whose server `dirty` echo is redundant.
    pub local_rebuilt: BTreeMap<[i32; 3], u64>,
    pub visible: BTreeSet<[i32; 3]>,
    pub epoch: u64,
    pub tick: u64,
    pub last_prefs_sig: u64,
    pub cached_prefs: Prefs,
    pub last_focus: [f64; 3],
    pub stats: FrameStats,
    pub revalidate_cursor: usize,
}

impl Default for ClientHolo {
    fn default() -> Self {
        Self {
            sync: None,
            loaded_geom: None,
            failed: None,
            placement: None,
            index: None,
            slots: Vec::new(),
            models_ready: false,
            setup_done: false,
            config_dir: None,
            active_level: None,
            local_want: None,
            sections: BTreeMap::new(),
            dirty: BTreeSet::new(),
            local_pending: BTreeMap::new(),
            local_rebuilt: BTreeMap::new(),
            visible: BTreeSet::new(),
            epoch: 1,
            tick: 0,
            last_prefs_sig: 0,
            cached_prefs: Prefs::default(),
            last_focus: [0.0; 3],
            stats: FrameStats::default(),
            revalidate_cursor: 0,
        }
    }
}

pub fn effective_alpha(sync: &HoloSync, prefs: Prefs) -> u32 {
    if sync.alpha_override == 0 {
        prefs.holo_alpha.clamp(12, 95)
    } else {
        u32::from(sync.alpha_override).clamp(12, 95)
    }
}

pub fn effective_radius(sync: &HoloSync, prefs: Prefs) -> u32 {
    if sync.radius_override == 0 {
        prefs.holo_radius.clamp(16, 256)
    } else {
        u32::from(sync.radius_override).clamp(16, 256)
    }
}

impl ClientHolo {
    pub fn bump_epoch(&mut self) {
        self.epoch = self.epoch.wrapping_add(1).max(1);
        self.sections.clear();
        self.dirty.clear();
        self.local_pending.clear();
        self.local_rebuilt.clear();
    }

    pub fn clear_geometry(&mut self) {
        self.loaded_geom = None;
        self.placement = None;
        self.index = None;
        self.slots.clear();
        self.models_ready = false;
        self.bump_epoch();
    }

    pub fn apply_sync(&mut self, msg: HoloSync) {
        // An authoritative command placement supersedes a stale read-only preview.
        self.local_want = None;
        if !msg.active {
            self.sync = Some(msg);
            self.failed = None;
            self.clear_geometry();
            self.stats = FrameStats::default();
            return;
        }
        if let Some(prev) = self.sync.as_ref().filter(|p| p.active) {
            if !prev.same_geometry(&msg) {
                self.failed = None;
                self.clear_geometry();
            } else {
                if msg.full {
                    self.bump_epoch();
                }
                for &pos in &msg.dirty {
                    self.mark_server_pos(&msg.dimension, pos);
                }
                for &chunk in &msg.chunks {
                    self.mark_chunk(&msg.dimension, chunk);
                }
            }
        } else {
            self.failed = None;
            self.clear_geometry();
        }
        self.sync = Some(msg);
    }

    pub fn level_load(&mut self, dimension: &str) {
        self.active_level = Some(dimension.to_string());
        self.bump_epoch();
    }

    /// On dimension replacement Starling fires `load(new)` before `unload(old)`: only an unload of
    /// the *current* level is a disconnect / world exit, which drops the synced placement too.
    pub fn level_unload(&mut self, dimension: &str) {
        if self.active_level.as_deref() == Some(dimension) {
            self.active_level = None;
            self.sync = None;
            self.failed = None;
            self.clear_geometry();
            self.visible.clear();
            self.stats = FrameStats::default();
        } else {
            self.bump_epoch();
        }
    }

    /// A one-line answer for the panel's subtitle (A4): what is loaded, how big it is, in which
    /// dimension, and which layer is showing. `None` when the client holds no active hologram,
    /// which is the only case where the panel shows its "no schematic" hint.
    ///
    /// Read from the same `HoloSync` the ghost draws from, so the panel can never name a file the
    /// ghost is not actually showing.
    pub fn loaded_summary(&self) -> Option<(String, [i32; 3], String, LayerMode, HoloMode)> {
        let sync = self.sync.as_ref().filter(|s| s.active)?;
        let (lo, hi) = self.placement.as_ref()?.bounds();
        let size = [0, 1, 2].map(|i| hi[i].saturating_sub(lo[i]).saturating_add(1));
        Some((
            sync.file_name.clone(),
            size,
            sync.dimension.clone(),
            sync.layer(),
            sync.mode(),
        ))
    }

    pub fn mark_dirty_key(&mut self, key: [i32; 3]) {
        if !self.sections.contains_key(&key) || self.dirty.contains(&key) {
            return;
        }
        if self.dirty.len() >= MAX_DIRTY_KEYS {
            self.bump_epoch();
        } else {
            self.dirty.insert(key);
        }
    }

    fn active_in(&self, dimension: &str) -> bool {
        self.sync
            .as_ref()
            .is_some_and(|s| s.active && s.dimension == dimension)
    }

    fn pos_touches(&self, pos: [i32; 3]) -> bool {
        let Some(p) = &self.placement else {
            return true;
        };
        p.in_bounds(pos)
            || FACE_OFFSETS.iter().any(|d| {
                let q = [
                    pos[0].saturating_add(d[0]),
                    pos[1].saturating_add(d[1]),
                    pos[2].saturating_add(d[2]),
                ];
                p.in_bounds(q)
            })
    }

    /// Whether a cached section may be submitted this frame. **Stale-while-revalidate**: a section
    /// with a matching [`SectionKey`] keeps drawing its prebuilt batches while `dirty` until `tick`
    /// atomically swaps in the rebuilt `CachedSection`, so edits never blank out a `16³` chunk.
    pub fn section_drawable(cached: &SectionKey, current: &SectionKey) -> bool {
        cached == current
    }

    fn track_local(&mut self, key: [i32; 3]) {
        if !self.sections.contains_key(&key) {
            return;
        }
        self.local_rebuilt.remove(&key);
        if self.local_pending.len() >= MAX_LOCAL_TRACK
            && !self.local_pending.contains_key(&key)
            && let Some(first) = self.local_pending.keys().next().copied()
        {
            self.local_pending.remove(&first);
        }
        self.local_pending.insert(key, self.tick);
    }

    fn note_rebuilt(&mut self, key: [i32; 3]) {
        if self.local_pending.remove(&key).is_none() {
            return;
        }
        if self.local_rebuilt.len() >= MAX_LOCAL_TRACK
            && let Some(first) = self.local_rebuilt.keys().next().copied()
        {
            self.local_rebuilt.remove(&first);
        }
        self.local_rebuilt.insert(key, self.tick);
    }

    /// Remote client prediction / server block packet: mark now and remember it so the server's
    /// coalesced `HoloSync.dirty` echo does not rebuild the same section a second time.
    pub fn mark_local_pos(&mut self, dimension: &str, pos: [i32; 3]) {
        if !self.active_in(dimension) || !self.pos_touches(pos) {
            return;
        }
        for_each_dirty_section(pos, |k| {
            self.track_local(k);
            self.mark_dirty_key(k);
        });
    }

    /// Server `HoloSync.dirty` batch: the sole edit notification on integrated servers (phones in
    /// singleplayer / LAN host); on remote clients skips only sections already rebuilt locally.
    pub fn mark_server_pos(&mut self, dimension: &str, pos: [i32; 3]) {
        if !self.active_in(dimension) || !self.pos_touches(pos) {
            return;
        }
        for_each_dirty_section(pos, |k| {
            let covered = self.local_pending.contains_key(&k)
                || self
                    .local_rebuilt
                    .get(&k)
                    .is_some_and(|&t| self.tick.saturating_sub(t) <= ECHO_SUPPRESS_TICKS);
            if !covered {
                self.mark_dirty_key(k);
            }
        });
    }

    pub fn mark_chunk(&mut self, dimension: &str, chunk: [i32; 2]) {
        if !self.sync.as_ref().is_some_and(|s| s.active && s.dimension == dimension) {
            return;
        }
        let keys: Vec<[i32; 3]> = self
            .sections
            .keys()
            .copied()
            .filter(|k| k[0] == chunk[0] && k[2] == chunk[1])
            .collect();
        for k in keys {
            self.mark_dirty_key(k);
        }
    }

    pub fn resolve_models(&mut self, assets: &dyn RenderAssets) {
        for slot in &mut self.slots {
            slot.model = slot
                .target
                .exact
                .and_then(|state| assets.block_state_model(state).ok());
        }
        // States absent from this game's registry simply keep `model: None`; overlays must still
        // highlight them, so readiness tracks setup rather than how many models resolved.
        self.models_ready = self.setup_done;
    }

    fn ensure_geometry(&mut self, host: &dyn Host) {
        let Some(sync) = self.sync.clone().filter(|s| s.active) else {
            return;
        };
        if self
            .loaded_geom
            .as_ref()
            .is_some_and(|g| g.same_geometry(&sync))
        {
            return;
        }
        if let Some((failed_for, _, _, _)) = &self.failed
            && failed_for.same_geometry(&sync)
        {
            return;
        }

        let dir = schematics_dir(host);
        let display_dir = dir.display().to_string();
        let loaded = (|| -> Result<(Placement, SectionPlan), LoadFailure> {
            let bytes = read_schematic_file(&dir, &sync.file_name)
                .map_err(|_| LoadFailure::MissingFile)?;
            if sync.source_hash != 0 && fnv1a64(&bytes) != sync.source_hash {
                return Err(LoadFailure::HashMismatch);
            }
            let (schem, _) = formats::load_pure(&bytes, DEFAULT_MAX_UNPACKED)
                .map_err(|e| LoadFailure::Parse(e.to_string()))?;
            let (rotation, mirror) = sync.transform();
            let placement = Placement::placed(
                sync.file_name.clone(),
                schem,
                sync.origin,
                rotation,
                mirror,
            )
            .map_err(LoadFailure::Parse)?;
            let index = SectionPlan::build(&placement);
            Ok((placement, index))
        })();

        match loaded {
            Ok((placement, index)) => {
                let states = host.block_states();
                self.slots = index
                    .palette
                    .iter()
                    .map(|want| {
                        let target = TargetState::resolve(host, want);
                        let opaque_cube = target.exact.is_some_and(|st| {
                            states.is_solid_render(st) == Some(true)
                                && states.has_block_entity(st) != Some(true)
                        });
                        let emission = target
                            .exact
                            .and_then(|st| states.light_emission(st))
                            .unwrap_or(0)
                            .min(15);
                        SlotInfo {
                            target,
                            model: None,
                            opaque_cube,
                            emission,
                        }
                    })
                    .collect();
                self.placement = Some(placement);
                self.index = Some(index);
                self.failed = None;
                self.loaded_geom = Some(sync);
                self.models_ready = false;
                self.bump_epoch();
            }
            Err(kind) => {
                self.clear_geometry();
                self.failed = Some((sync, kind, display_dir, false));
            }
        }
    }

    /// Resolve palette models on the client world host once per geometry / resource generation.
    fn resolve_models_on_client(&mut self, host: &dyn ClientHost) {
        let assets = host.render_assets();
        self.resolve_models(assets);
        self.models_ready = true;
    }

    pub fn tick(&mut self, host: &mut dyn ClientHost, prefs: Prefs) {
        self.tick = self.tick.wrapping_add(1);
        self.cached_prefs = prefs;
        if !host.on(MOD_ID) || !prefs.enabled {
            if self.loaded_geom.is_some() || !self.sections.is_empty() {
                self.clear_geometry();
                self.stats = FrameStats::default();
            }
            return;
        }
        let Some(player) = host.local_player() else {
            return;
        };
        let dim = host.dimension().to_string();
        if self.active_level.as_deref() != Some(dim.as_str()) {
            self.level_load(&dim);
        }
        if let Some(pos) = player.entity().position(host)
            && pos.iter().all(|v| v.is_finite())
        {
            self.last_focus = pos;
        }

        // A server that does not run the mod can never send a snapshot. If the player loaded a
        // file here instead, build the same snapshot locally so the ghost still draws: display
        // only, with Easy Place forced off, because nothing on this side can answer a request.
        if !host.has_channel(&payload_id())
            && let Some(mut want) = self.local_want.clone()
        {
            // One `stat` per tick; the file is read and hashed only when it changed on disk.
            let stamp = local_stamp(host, &want.file_name);
            if stamp != want.stamp {
                want.stamp = stamp;
                want.source_hash = read_schematic_file(&schematics_dir(host), &want.file_name)
                    .map(|bytes| fnv1a64(&bytes))
                    .unwrap_or(0);
                want.revision = want.revision.wrapping_add(1).max(1);
                self.local_want = Some(want.clone());
                self.loaded_geom = None;
                self.failed = None;
            }
            let wanted = want.snapshot(&dim, prefs);
            let differs = self.sync.as_ref().is_none_or(|cur| {
                !cur.same_geometry(&wanted)
                    || cur.load_id != wanted.load_id
                    || cur.holo_mode != wanted.holo_mode
                    || cur.tint_mode != wanted.tint_mode
                    || cur.placed_mode != wanted.placed_mode
                    || cur.frame_mode != wanted.frame_mode
            });
            if differs {
                self.sync = Some(wanted);
            }
        }

        let read_host: &dyn Host = host;
        self.ensure_geometry(read_host);
        self.notify_failure(host);

        let Some(sync) = self.sync.clone().filter(|s| s.active) else {
            return;
        };
        if sync.dimension != dim {
            return;
        }
        let sig = prefs.holo_render_sig();
        if sig != self.last_prefs_sig {
            self.last_prefs_sig = sig;
            self.bump_epoch();
        }
        if !self.models_ready && self.setup_done {
            self.resolve_models_on_client(host);
        }
        let (Some(placement), Some(index)) = (&self.placement, &self.index) else {
            return;
        };
        let mode = sync.mode();
        if mode == HoloMode::Off {
            if !self.sections.is_empty() {
                self.sections.clear();
                self.dirty.clear();
                self.local_pending.clear();
                self.local_rebuilt.clear();
            }
            return;
        }
        let Some(level) = host.level(&dim) else {
            return;
        };

        let radius = effective_radius(&sync, prefs);
        let key = SectionKey {
            epoch: self.epoch,
            layer: sync.layer(),
            mode,
            placed: sync.placed(),
            tint: sync.tint(),
            alpha: effective_alpha(&sync, prefs),
            prefs_sig: sig,
        };
        let focus = self.last_focus;
        let r2 = f64::from(radius) * f64::from(radius);
        let extra_r2 = {
            let r = radius.min(MAX_EXTRA_RADIUS);
            f64::from(r) * f64::from(r)
        };
        let show_extra =
            prefs.holo_show_extra && key.tint != TintMode::Models && prefs.holo_overlay_alpha > 0;

        let mut candidates: BTreeMap<[i32; 3], (f64, bool)> = BTreeMap::new();
        for &sec in index.sections.keys() {
            let Some(origin) = section_origin(sec) else { continue };
            if !mode.section_intersects(key.layer, origin) {
                continue;
            }
            let d2 = section_dist2(origin, focus);
            if d2 <= r2 {
                candidates.insert(sec, (d2, true));
            }
        }
        if show_extra {
            for &(lo, hi) in index.regions.iter().take(64) {
                for sec in sections_in_box(lo, hi, focus, radius.min(MAX_EXTRA_RADIUS), 512) {
                    if candidates.contains_key(&sec) {
                        continue;
                    }
                    let Some(origin) = section_origin(sec) else { continue };
                    if !mode.section_intersects(key.layer, origin) {
                        continue;
                    }
                    let d2 = section_dist2(origin, focus);
                    if d2 <= extra_r2 {
                        candidates.insert(sec, (d2, false));
                    }
                }
            }
        }
        // Matching-key sections already near the camera (including dirty ones waiting for their
        // atomic swap) stay resident even past the candidate scan cap.
        for (&sec, cached) in &self.sections {
            if cached.key == key
                && let Some(origin) = section_origin(sec)
            {
                let d2 = section_dist2(origin, focus);
                if d2 <= r2 {
                    candidates.entry(sec).or_insert((d2, true));
                }
            }
        }
        let mut ordered: Vec<([i32; 3], f64, bool, bool)> = candidates
            .into_iter()
            .map(|(sec, (d2, has_cells))| {
                let back = !self.visible.is_empty() && !self.visible.contains(&sec);
                (sec, d2, back && !has_cells, self.dirty.contains(&sec))
            })
            .collect();
        // Dirty sections rebuild before background streaming, so an edited block drops its stale
        // ghost / wrong-block shell on the very next tick with `first_in_tick` budget headroom.
        ordered.sort_by(|a, b| {
            b.3.cmp(&a.3)
                .then_with(|| a.1.total_cmp(&b.1))
                .then(a.2.cmp(&b.2))
                .then(a.0.cmp(&b.0))
        });
        ordered.truncate(prefs.holo_max_sections);
        let keep: BTreeSet<[i32; 3]> = ordered.iter().map(|e| e.0).collect();
        self.sections.retain(|sec, _| keep.contains(sec));
        self.dirty.retain(|sec| keep.contains(sec));
        self.local_pending.retain(|sec, _| keep.contains(sec));
        self.local_rebuilt.retain(|sec, t| {
            keep.contains(sec) && self.tick.saturating_sub(*t) <= ECHO_SUPPRESS_TICKS
        });
        while self.local_pending.len() > MAX_LOCAL_TRACK
            && let Some(first) = self.local_pending.keys().next().copied()
        {
            self.local_pending.remove(&first);
        }
        while self.local_rebuilt.len() > MAX_LOCAL_TRACK
            && let Some(first) = self.local_rebuilt.keys().next().copied()
        {
            self.local_rebuilt.remove(&first);
        }

        if self.tick.is_multiple_of(REVALIDATE_INTERVAL) && !self.sections.is_empty() {
            let keys: Vec<[i32; 3]> = ordered.iter().map(|e| e.0).collect();
            let start = self.revalidate_cursor % keys.len();
            self.revalidate_cursor = self.revalidate_cursor.wrapping_add(1);
            if let Some(&sec) = keys.get(start)
                && let Some(cached) = self.sections.get(&sec)
                && self.tick.saturating_sub(cached.built_tick) >= REVALIDATE_AGE
            {
                self.dirty.insert(sec);
            }
        }

        let mut budget = TickBudget::default();
        let read_host: &dyn ClientHost = host;
        // `placement` / `index` borrow `self` across `build_section`; defer `&mut self` echo tracking
        // until the loop ends (field-disjoint `dirty` / `sections` updates above stay in-loop).
        let mut rebuilt = Vec::new();
        for (sec, _, _, _) in ordered {
            let fresh = self
                .sections
                .get(&sec)
                .is_some_and(|c| c.key == key && !self.dirty.contains(&sec));
            if fresh {
                continue;
            }
            if !budget.can_start_section() {
                break;
            }
            let first = budget.sections_left == TickBudget::default().sections_left;
            let built = build_section(
                read_host,
                level,
                placement,
                index,
                &self.slots,
                sec,
                key,
                prefs,
                &mut budget,
                first,
                self.tick,
            );
            if let Some(cached) = built {
                self.dirty.remove(&sec);
                self.sections.insert(sec, cached);
                rebuilt.push(sec);
                budget.finish_section();
            } else {
                // Out of single-section headroom; keep drawing the old batch and resume next tick.
                break;
            }
        }
        for sec in rebuilt {
            self.note_rebuilt(sec);
        }
    }

    fn notify_failure(&mut self, host: &mut dyn ClientHost) {
        let Some((sync, kind, dir, notified)) = self.failed.as_mut() else {
            return;
        };
        if *notified {
            return;
        }
        *notified = true;
        let line = match kind {
            LoadFailure::MissingFile => tr2(
                "msg.holo_client_missing",
                "Hologram: copy '%s' into this device's %s (HUD and materials already work).",
                s(&sync.file_name),
                s(dir.as_str()),
            ),
            LoadFailure::HashMismatch => tr2(
                "msg.holo_client_hash",
                "Hologram: '%s' on this device differs from the loaded file; copy the same file into %s.",
                s(&sync.file_name),
                s(dir.as_str()),
            ),
            LoadFailure::Parse(err) => tr2(
                "msg.holo_client_parse",
                "Hologram could not read '%s' on this client: %s",
                s(&sync.file_name),
                s(err.as_str()),
            ),
        };
        let _ = host.chat_line(colored(line, YELLOW));
    }

    pub fn submit(
        &mut self,
        _host: &dyn ClientHost,
        focus: [f64; 3],
        dimension: &str,
        visible_sections: &[mod_api::RenderableSection],
        draw: &mut dyn WorldDrawContext,
    ) {
        self.visible.clear();
        for sec in visible_sections.iter().take(4_096) {
            self.visible.insert(section_key(sec.origin));
        }
        let prefs = self.cached_prefs;
        let Some(sync) = self.sync.as_ref().filter(|s| {
            s.active
                && s.dimension == dimension
                && self.loaded_geom.as_ref().is_some_and(|g| g.same_geometry(s))
        }) else {
            self.stats = FrameStats::default();
            return;
        };
        let mode = sync.mode();
        if mode == HoloMode::Off || !self.models_ready || !focus.iter().all(|v| v.is_finite()) {
            self.stats = FrameStats::default();
            return;
        }
        let radius = effective_radius(sync, prefs);
        let r2 = f64::from(radius) * f64::from(radius);
        let key = SectionKey {
            epoch: self.epoch,
            layer: sync.layer(),
            mode,
            placed: sync.placed(),
            tint: sync.tint(),
            alpha: effective_alpha(sync, prefs),
            prefs_sig: self.last_prefs_sig,
        };
        // Stale-while-revalidate: matching-key cached sections (dirty ones included) keep drawing
        // their prebuilt batches until `tick` atomically swaps the rebuilt section in. Zero world
        // reads here, and no `16³` chunk ever vanishes for a frame while it revalidates.
        let mut near: Vec<(f64, [i32; 3])> = self
            .sections
            .iter()
            .filter(|(sec, c)| {
                Self::section_drawable(&c.key, &key)
                    && section_origin(**sec)
                        .is_some_and(|origin| section_dist2(origin, focus) <= r2)
            })
            .filter_map(|(sec, _)| {
                section_origin(*sec).map(|origin| (section_dist2(origin, focus), *sec))
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));

        let mut budget = DrawBudget::new(prefs.holo_max_models, prefs.holo_max_quads);
        let mut used_sections = 0usize;
        for (_, sec) in near {
            if budget.models_left == 0 && budget.quads_left == 0 {
                budget.truncated = true;
                break;
            }
            let Some(cached) = self.sections.get(&sec) else { continue };
            let before_m = budget.models_taken;
            let before_q = budget.quads_taken;
            for batch in &cached.batches {
                if batch.instances.is_empty() {
                    continue;
                }
                let n = budget.take_models(batch.instances.len());
                if n > 0 {
                    let _ = draw.draw_model_instances(batch.model, &batch.instances[..n]);
                }
            }
            let qn = budget.take_quads(cached.quads.len());
            if qn > 0 {
                let _ = draw.quads(&cached.quads[..qn]);
            }
            if budget.models_taken > before_m || budget.quads_taken > before_q {
                used_sections += 1;
            }
        }

        let mut lines_drawn = 0usize;
        let frame = sync.frame();
        if frame != FrameMode::Off && let Some(p) = &self.placement {
            let lines = guide_lines(p.bounds(), p.origin, sync.guide_layer(), frame);
            lines_drawn = lines.len();
            let _ = draw.lines(&lines);
        }
        self.stats = FrameStats {
            sections: used_sections,
            models: budget.models_taken,
            quads: budget.quads_taken,
            lines: lines_drawn,
            truncated: budget.truncated,
        };
    }
}

/// Guide lines by [`FrameMode`]: `Off` = 0; `Layer` = one block-floor ring + 3 origin axes
/// (7 lines, or 11 for a two-plane range); `Box` adds the 12-edge placement box (at most 23 lines).
pub fn guide_lines(
    bounds: ([i32; 3], [i32; 3]),
    origin: [i32; 3],
    layer: LayerMode,
    frame: FrameMode,
) -> Vec<WorldLine> {
    if frame == FrameMode::Off {
        return Vec::new();
    }
    let (lo, hi) = bounds;
    let mut out = Vec::with_capacity(23);
    if frame == FrameMode::Box {
        for (from, to) in box_edges(lo, hi) {
            out.push(WorldLine::new(from, to, BOX_ARGB, 1.5, WorldDepth::Tested));
        }
    }
    for (from, to) in layer_edges(lo, hi, layer) {
        out.push(WorldLine::new(from, to, LAYER_ARGB, 2.0, WorldDepth::Tested));
    }
    for ((from, to), argb) in origin_axes(origin).into_iter().zip(AXIS_ARGB) {
        out.push(WorldLine::new(from, to, argb, 2.5, WorldDepth::Tested));
    }
    out
}

/// Enumerate `16³` section keys overlapping `[lo, hi]` within `radius` of `focus`, bounded by `cap`.
pub fn sections_in_box(
    lo: [i32; 3],
    hi: [i32; 3],
    focus: [f64; 3],
    radius: u32,
    cap: usize,
) -> Vec<[i32; 3]> {
    if cap == 0 {
        return Vec::new();
    }
    let r = i64::from(radius);
    let f = focus.map(|v| if v.is_finite() { v.floor() as i64 } else { 0 });
    let c_lo = [0, 1, 2].map(|i| i64::from(lo[i]).max(f[i].saturating_sub(r)) >> 4);
    let c_hi = [0, 1, 2].map(|i| i64::from(hi[i]).min(f[i].saturating_add(r)) >> 4);
    let mut out = Vec::new();
    'outer: for sx in c_lo[0]..=c_hi[0] {
        for sy in c_lo[1]..=c_hi[1] {
            for sz in c_lo[2]..=c_hi[2] {
                let [Ok(x), Ok(y), Ok(z)] = [sx, sy, sz].map(i32::try_from) else {
                    continue;
                };
                let key = [x, y, z];
                if out.len() >= cap {
                    break 'outer;
                }
                out.push(key);
            }
        }
    }
    out
}

/// Refine the rare same-block non-exact branch with Litematica/`schem_core::verify` property rules:
/// neighbour-driven (`waterlogged`, fence/pane/wall sides, stair `shape`) and redstone power props
/// stay `Correct`, while a real build property such as `facing` or `half` stays `WrongState`.
pub fn refine_same_block(
    want: &SchemState,
    actual_text: Option<&str>,
    replaceable: bool,
    fast: CellVis,
) -> CellVis {
    if fast != CellVis::WrongState && !(fast == CellVis::Missing && replaceable) {
        return fast;
    }
    let Some(parsed) = actual_text.and_then(SchemState::parse) else {
        return fast;
    };
    verify::classify_power(Some(want), &parsed, replaceable, false, false)
        .map_or(fast, refine_verify)
}

#[allow(clippy::too_many_arguments)]
pub fn classify_live(
    host: &dyn Host,
    want: &SchemState,
    slot: &SlotInfo,
    got: Option<mod_api::BlockState>,
) -> (CellVis, bool) {
    let states = host.block_states();
    let Some(actual) = got else {
        return (CellVis::Missing, false);
    };
    let air = states.is_air(actual).unwrap_or(false);
    let replaceable = states.replaceable(actual).unwrap_or(false);
    let same_block = slot.target.block == Some(actual.block());
    let exact_known = slot.target.exact.is_some();
    let exact = slot.target.exact == Some(actual) || (!exact_known && same_block);
    let fast = classify_facts(
        false,
        exact_known,
        ActualFacts {
            loaded: true,
            air,
            replaceable,
            exact,
            same_block,
        },
    )
    .unwrap_or(CellVis::Correct);
    if fast == CellVis::WrongState || (fast == CellVis::Missing && replaceable && same_block && !air)
    {
        let text = host.block_state_string(actual);
        let refined = refine_same_block(want, text.as_deref(), replaceable, fast);
        return (refined, true);
    }
    (fast, true)
}

fn ghost_light(level: LevelRef, host: &dyn Host, pos: [i32; 3], emission: u8, loaded: bool) -> LightCoords {
    if !loaded {
        return LightCoords::new(emission.max(10), 15).unwrap_or(LightCoords::FULL_BRIGHT);
    }
    let block = level
        .brightness(host, LightLayer::Block, pos)
        .unwrap_or(0)
        .clamp(0, 15) as u8;
    let sky = level
        .brightness(host, LightLayer::Sky, pos)
        .unwrap_or(0)
        .clamp(0, 15) as u8;
    // Keep underground schematic ghosts legible on phone screens while following sky light.
    LightCoords::new(block.max(emission).max(7), sky.max(5)).unwrap_or(LightCoords::FULL_BRIGHT)
}

fn neighbor_slot(
    index: &SectionPlan,
    active: &BTreeMap<[i32; 3], u32>,
    pos: [i32; 3],
    face: usize,
    mode: HoloMode,
    layer: LayerMode,
) -> Option<u32> {
    let d = FACE_OFFSETS[face];
    let n = [
        pos[0].checked_add(d[0])?,
        pos[1].checked_add(d[1])?,
        pos[2].checked_add(d[2])?,
    ];
    if !mode.contains(layer, n[1]) {
        return None;
    }
    if let Some(&slot) = active.get(&n) {
        return Some(slot);
    }
    if section_key(n) == section_key(pos) {
        return None;
    }
    let cells = index.sections.get(&section_key(n))?;
    cells
        .binary_search_by_key(&n, |c: &IndexedCell| c.pos)
        .ok()
        .and_then(|i| cells.get(i))
        .map(|c| c.slot)
}

/// True only where region precedence explicitly asks for air (`structure_void` stays `None`).
fn wants_air_cell(placement: &Placement, pos: [i32; 3]) -> bool {
    placement
        .wanted_ref(pos)
        .is_some_and(|r| placement.palette_state(r).is_air())
}

fn take_section_read(
    budget: &mut TickBudget,
    reads: &mut usize,
    limit: usize,
    first_in_tick: bool,
) -> bool {
    if *reads >= limit {
        return false;
    }
    if budget.take_read() || first_in_tick {
        *reads += 1;
        true
    } else {
        false
    }
}

#[allow(clippy::too_many_arguments)]
fn build_section(
    host: &dyn Host,
    level: LevelRef,
    placement: &Placement,
    index: &SectionPlan,
    slots: &[SlotInfo],
    sec: [i32; 3],
    key: SectionKey,
    prefs: Prefs,
    budget: &mut TickBudget,
    first_in_tick: bool,
    now: u64,
) -> Option<CachedSection> {
    let origin = section_origin(sec)?;
    let upper = origin.map(|c| c.saturating_add(15));
    let empty: &[IndexedCell] = &[];
    let all_cells = index.sections.get(&sec).map_or(empty, Vec::as_slice);
    let mut active: BTreeMap<[i32; 3], u32> = BTreeMap::new();
    for cell in all_cells {
        if key.mode.contains(key.layer, cell.pos[1]) {
            active.insert(cell.pos, cell.slot);
        }
    }
    let tint = key.tint;
    let show_extra =
        prefs.holo_show_extra && tint != TintMode::Models && prefs.holo_overlay_alpha > 0;
    let extra_volume: usize = if show_extra {
        index
            .regions
            .iter()
            .take(64)
            .map(|&(lo, hi)| {
                let a = [0, 1, 2].map(|i| lo[i].max(origin[i]));
                let b = [0, 1, 2].map(|i| hi[i].min(upper[i]));
                if (0..3).any(|i| a[i] > b[i]) {
                    0
                } else {
                    [0, 1, 2]
                        .map(|i| i64::from(b[i]) - i64::from(a[i]) + 1)
                        .into_iter()
                        .fold(1i64, i64::saturating_mul)
                        .clamp(0, 4_096) as usize
                }
            })
            .fold(0usize, usize::saturating_add)
    } else {
        0
    };
    let needed_reads = active.len().saturating_add(extra_volume);
    let read_limit = if first_in_tick {
        MAX_SECTION_READS.min(budget.reads_left.max(needed_reads.min(MAX_SECTION_READS)))
    } else {
        budget.reads_left
    };
    let detail_limit = if first_in_tick {
        MAX_SECTION_DETAILS.min(budget.detailed_left.max(active.len().min(MAX_SECTION_DETAILS)))
    } else {
        budget.detailed_left
    };
    if needed_reads > read_limit || active.len() > detail_limit {
        return None;
    }

    let model_argb = with_alpha(0x00FF_FFFF, model_alpha_pct(key.alpha));
    let overlay_pct = prefs.holo_overlay_alpha.min(100);
    let colors = prefs.holo_colors;
    let mut by_slot: BTreeMap<u32, Vec<ModelInstance>> = BTreeMap::new();
    let mut quads = Vec::new();
    let mut reads = 0usize;

    // Pass 1: one world read + one classification per active wanted cell. Neighbor tint lookups
    // in pass 2 hit `vis_by_pos` in memory, so status-aware shell culling costs zero extra reads.
    let mut classified: Vec<([i32; 3], u32, CellVis, bool)> = Vec::with_capacity(active.len());
    let mut vis_by_pos: BTreeMap<[i32; 3], CellVis> = BTreeMap::new();
    for (&pos, &slot_id) in &active {
        if !take_section_read(budget, &mut reads, read_limit, first_in_tick) {
            return None;
        }
        if !budget.take_detail() && !first_in_tick {
            return None;
        }
        let (Some(want), Some(info)) = (
            index.palette.get(slot_id as usize),
            slots.get(slot_id as usize),
        ) else {
            continue;
        };
        let got = level.block_state(host, pos);
        let (vis, loaded) = classify_live(host, want, info, got);
        if draws_status_overlay(tint, key.placed, vis) {
            vis_by_pos.insert(pos, vis);
        }
        classified.push((pos, slot_id, vis, loaded));
    }

    // Pass 2: emit true-colour ghost models and only exterior same-status tint shell faces.
    for (pos, slot_id, vis, loaded) in classified {
        let Some(info) = slots.get(slot_id as usize) else {
            continue;
        };
        let want_model = matches!(
            vis,
            CellVis::Missing | CellVis::WrongBlock | CellVis::WrongState | CellVis::Extra
        ) && info.model.is_some();
        if want_model {
            let mut covered = [false; 6];
            for (face, cov) in covered.iter_mut().enumerate() {
                *cov = neighbor_slot(index, &active, pos, face, key.mode, key.layer)
                    .and_then(|ns| slots.get(ns as usize))
                    .is_some_and(|ni| cull_pair(info.opaque_cube, ni.opaque_cube, prefs.holo_cull_inner));
            }
            let mut inst = ModelInstance::at(pos.map(f64::from), 0xFFFF_FFFF)
                .with_color(model_argb)
                .with_hidden_faces(crate::holo_core::hidden_mask(covered, prefs.holo_cull_inner));
            inst.light = ghost_light(level, host, pos, info.emission, loaded);
            by_slot.entry(slot_id).or_default().push(inst);
        }
        if let Some(argb) =
            status_overlay_argb(tint, key.placed, vis, loaded, colors, overlay_pct)
        {
            let nvis = FACE_OFFSETS.map(|d| {
                let n = [
                    pos[0].checked_add(d[0])?,
                    pos[1].checked_add(d[1])?,
                    pos[2].checked_add(d[2])?,
                ];
                vis_by_pos.get(&n).copied()
            });
            for (face, open) in tint_shell_faces(nvis, vis, true).into_iter().enumerate() {
                if open {
                    quads.push(WorldQuad::new(
                        face_corners(pos, face, OVERLAY_EPS),
                        argb,
                        WorldDepth::Tested,
                    ));
                }
            }
        }
    }

    if show_extra {
        let extra_argb = with_alpha(colors.rgb_for(CellVis::Extra), overlay_pct);
        let states = host.block_states();
        'regions: for &(rlo, rhi) in index.regions.iter().take(64) {
            let a = [0, 1, 2].map(|i| rlo[i].max(origin[i]));
            let b = [0, 1, 2].map(|i| rhi[i].min(upper[i]));
            if (0..3).any(|i| a[i] > b[i]) {
                continue;
            }
            for y in a[1]..=b[1] {
                if !key.mode.contains(key.layer, y) {
                    continue;
                }
                for z in a[2]..=b[2] {
                    for x in a[0]..=b[0] {
                        let pos = [x, y, z];
                        if active.contains_key(&pos) {
                            continue;
                        }
                        if !take_section_read(budget, &mut reads, read_limit, first_in_tick) {
                            break 'regions;
                        }
                        let Some(actual) = level.block_state(host, pos) else {
                            continue;
                        };
                        if states.is_air(actual).unwrap_or(true)
                            || states.replaceable(actual).unwrap_or(false)
                        {
                            continue;
                        }
                        if !budget.take_detail() && !first_in_tick {
                            break 'regions;
                        }
                        if !wants_air_cell(placement, pos) {
                            continue;
                        }
                        // Extra world blocks are sparse; cap their highlight quads per section.
                        for face in 0..FACE_OFFSETS.len() {
                            if quads.len() >= MAX_SECTION_DETAILS * 6 {
                                break 'regions;
                            }
                            quads.push(WorldQuad::new(
                                face_corners(pos, face, OVERLAY_EPS),
                                extra_argb,
                                WorldDepth::Tested,
                            ));
                        }
                    }
                }
            }
        }
    }

    let batches = by_slot
        .into_iter()
        .filter_map(|(slot_id, instances)| {
            let model = slots.get(slot_id as usize)?.model?;
            (!instances.is_empty()).then_some(SectionBatch { model, instances })
        })
        .collect();
    Some(CachedSection {
        key,
        built_tick: now,
        batches,
        quads,
    })
}

/// Apply a change to the client-only placement and report it.
fn local_apply<F>(client: &Arc<Mutex<ClientHolo>>, host: &mut dyn ClientHost, f: F, msg: Text) -> Option<i32>
where
    F: FnOnce(&mut LocalWant),
{
    {
        let mut st = lock(client);
        let Some(want) = st.local_want.as_mut() else {
            let none = tr0("msg.local_none",
                "No client-side build is loaded. Use /schemlocal load <file>.",
            );
            drop(st);
            let _ = host.chat_line(colored(none, GRAY));
            return Some(0);
        };
        f(want);
        want.revision = want.revision.wrapping_add(1).max(1);
        // Force a rebuild from the new want on the next tick.
        st.loaded_geom = None;
    }
    let _ = host.chat_line(colored(msg, GREEN));
    Some(1)
}

/// Size + modification time of a schematic file, for change detection without re-reading it.
fn local_stamp(host: &dyn Host, file_name: &str) -> Option<(u64, u64)> {
    let path = schematics_dir(host).join(file_name);
    let meta = std::fs::metadata(path).ok()?;
    let mtime = meta
        .modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_secs())?;
    Some((meta.len(), mtime))
}

/// One string or integer argument of a client command, by its registered name.
fn local_arg(cmd: &CommandInvocation, name: &str) -> Option<String> {
    match cmd.argument(name)? {
        CommandArgumentValue::String(v) => Some(v.clone()),
        CommandArgumentValue::Integer(v) => Some(v.to_string()),
        _ => None,
    }
}

/// A named integer argument, for `/schemlocal layer <y>`.
fn local_int(cmd: &CommandInvocation, name: &str) -> Option<i32> {
    match cmd.argument(name)? {
        CommandArgumentValue::Integer(v) => Some(*v),
        _ => None,
    }
}

/// The three named integers of `/schemlocal pos <x> <y> <z>`.
fn local_pos(cmd: &CommandInvocation) -> Option<[i32; 3]> {
    Some([
        local_int(cmd, "x")?,
        local_int(cmd, "y")?,
        local_int(cmd, "z")?,
    ])
}

/// "I could not find that file", said in a way a player can act on: the exact folder, tappable.
///
/// A bare "not found" is useless on a phone: the folder is buried in `Android/data`, and its
/// name differs between builds. Printing the path the mod really looked in ends the guessing.
fn local_missing_file(host: &mut dyn ClientHost, name: &str) {
    let bad = tr1(
        "msg.local_not_found",
        "File '%s' is not in the schematics folder.",
        s(name),
    );
    let _ = host.chat_line(colored(bad, RED));
    let dir = schematics_dir(host);
    let shown = dir.display().to_string();
    let _ = host.chat_line(row(vec![
        tr0("msg.local_folder_label", "Folder: "),
        copy_button(s(&shown), &shown),
    ]));
    let tip = tr1(
        "msg.local_list_tip",
        "Run /schemlocal alone to see this phone's files, or put the file here: %s",
        copy_button(s(&shown), &shown),
    );
    let _ = host.chat_line(colored(tip, AQUA));
}

/// `/schemlocal` with no argument: the files found on this phone, one tap each.
///
/// This is the whole point of the command: a player should never have to know a folder path or
/// type a file name. If nothing is there, the reply says where to put the file, in plain words.
fn local_list(host: &mut dyn ClientHost) -> Option<i32> {
    let dir = schematics_dir(host);
    let files = list_files(&dir);
    if files.is_empty() {
        let title = tr0(
            "msg.local_list_empty",
            "No schematic files found yet. Put a .litematic file in the schematics folder below, then run /schemlocal again.",
        );
        let _ = host.chat_line(colored(title, YELLOW));
        // The full path as a tap-to-copy button: one tap, then paste it in your Files app.
        let shown = dir.display().to_string();
        let _ = host.chat_line(row(vec![
            tr0("msg.local_folder_label", "Folder: "),
            copy_button(s(&shown), &shown),
        ]));
        let steps = tr0(
            "msg.local_list_steps",
            "Android: Files app > Android/data > the Starling folder > files > config > create a folder named schematics > put the file there.",
        );
        let _ = host.chat_line(colored(steps, AQUA));
        return Some(0);
    }
    let header = tr1(
        "msg.local_list_header",
        "Tap a file to show its ghost on this client (%s files):",
        s(files.len()),
    );
    let _ = host.chat_line(heading(header));
    // Chat is narrow: keep the first screenful, then say how to see the rest.
    const SHOWN: usize = 8;
    for entry in files.iter().take(SHOWN) {
        let kib = entry.size.div_ceil(1024);
        let line = row(vec![
            tr2("msg.list_row", "%s (%s KiB) ", s(&entry.name), s(kib)),
            run_button(
                tr0("msg.load_button", "[Load]"),
                format!("/schemlocal load {}", schem_core::plan::quote_arg(&entry.name)),
                GREEN,
            ),
        ]);
        let _ = host.chat_line(line);
    }
    if files.len() > SHOWN {
        let more = tr1(
            "msg.local_list_more",
            "and %s more - open the folder to see them all.",
            s(files.len() - SHOWN),
        );
        let _ = host.chat_line(colored(more, GRAY));
    }
    Some(files.len().min(SHOWN) as i32)
}

/// `/schemlocal load <file>`: build the ghost here, for a server without this mod.
fn client_local(
    client: &Arc<Mutex<ClientHolo>>,
    host: &mut dyn ClientHost,
    action: &str,
    cmd: &CommandInvocation,
) -> Option<i32> {
    let arg = local_arg(cmd, "file");
    let arg = arg.as_deref();
    match action {
        "list" => local_list(host),
        "load" => {
            let Some(name) = arg.map(str::trim).filter(|n| !n.is_empty()) else {
                let line = tr0("msg.local_usage",
                    "Usage: /schemlocal load <file> | layer <y|here> | pos <x y z> | rotate | off",
                );
                let _ = host.chat_line(colored(line, YELLOW));
                return Some(0);
            };
            if schem_core::plan::check_file_query(name).is_err() {
                local_missing_file(host, name);
                return Some(0);
            }
            let dir = schematics_dir(host);
            let Ok(bytes) = read_schematic_file(&dir, name) else {
                local_missing_file(host, name);
                return Some(0);
            };
            let (schem, _) = match formats::load_pure(&bytes, DEFAULT_MAX_UNPACKED) {
                Ok(parsed) => parsed,
                Err(e) => {
                    let bad = tr2("msg.load_failed", "Could not load %s: %s", s(name), s(&e));
                    let _ = host.chat_line(colored(bad, RED));
                    return Some(0);
                }
            };
            let feet = host
                .local_player()
                .and_then(|p| p.entity().position(host))
                .map_or([0, 64, 0], |p| {
                    [p[0].floor() as i32, p[1].floor() as i32, p[2].floor() as i32]
                });
            // The lowest layer that actually holds something: empty bottom layers must not float
            // the build. Walk the placement's own world positions, which already account for the
            // schematic's written size and its origin.
            let feettmp = [0, 0, 0];
            let lowest = Placement::placed(
                name.to_string(),
                schem.clone(),
                feettmp,
                Rotation::None,
                Mirror::None,
            )
            .ok()
            .and_then(|p| {
                let (lo, hi) = p.bounds();
                (lo[1]..=hi[1]).find(|&y| {
                    (lo[0]..=hi[0]).any(|x| {
                        (lo[2]..=hi[2]).any(|z| p.wanted([x, y, z]).is_some_and(|b| !b.is_air()))
                    })
                })
            })
            .unwrap_or(0);
            {
                let mut st = lock(client);
                st.local_want = Some(LocalWant {
                    file_name: name.to_string(),
                    origin: [feet[0], feet[1] - lowest, feet[2]],
                    rotation: 0,
                    mirror: 0,
                    layer_kind: 0,
                    layer_a: feet[1],
                    layer_b: feet[1],
                    revision: 1,
                    stamp: None,
                    source_hash: fnv1a64(&bytes),
                });
                st.sync = None;
                st.clear_geometry();
            }
            let line = tr1("msg.local_loaded",
                "Loaded %s on this client only: the ghost is shown, nothing is placed for you.",
                s(name),
            );
            let _ = host.chat_line(colored(line, GREEN));
            let hint = tr0("msg.local_hint",
                "Place blocks by hand. /schemlocal layer here moves it to your feet, /schemlocal off clears it.",
            );
            let _ = host.chat_line(colored(hint, GRAY));
            Some(1)
        }
        "off" => {
            let mut st = lock(client);
            st.local_want = None;
            st.sync = None;
            st.clear_geometry();
            drop(st);
            let line = tr0("msg.local_off", "Client-side build cleared.");
            let _ = host.chat_line(colored(line, GREEN));
            Some(1)
        }
        "layer" => {
            let Some(raw) = local_arg(cmd, "where") else {
                let line = tr0("msg.local_layer", "Use /schemlocal layer <y|here>.");
                let _ = host.chat_line(colored(line, YELLOW));
                return Some(0);
            };
            let delta = match raw.as_str() {
                "next" => Some(1),
                "prev" => Some(-1),
                _ => None,
            };
            let anchor = lock(client).local_want.as_ref().map(|w| w.layer_a);
            let y = if let (Some(delta), Some(anchor)) = (delta, anchor) {
                anchor.saturating_add(delta)
            } else if raw == "here" || raw == "~" {
                host.local_player()
                    .and_then(|p| p.entity().position(host))
                    .map_or(0, |p| p[1].floor() as i32)
            } else {
                match raw.parse::<i32>() {
                    Ok(v) => v,
                    Err(_) => {
                        let line = tr0("msg.local_layer", "Use /schemlocal layer <y|here>.");
                        let _ = host.chat_line(colored(line, YELLOW));
                        return Some(0);
                    }
                }
            };
            let msg = tr1("msg.local_layer_set", "Client build layer: Y=%s", s(y));
            local_apply(client, host, |w| {
                // 1 = one layer; 0 (the load default) draws the whole ghost, like a holoprint.
                w.layer_kind = 1;
                w.layer_a = y;
                w.layer_b = y;
            }, msg)
        }
        "pos" => {
            let Some(at) = local_pos(cmd) else {
                let line = tr0("msg.local_pos", "Use /schemlocal pos <x> <y> <z>.");
                let _ = host.chat_line(colored(line, YELLOW));
                return Some(0);
            };
            let msg = tr1("msg.local_moved",
                "Client build moved to %s.",
                s(format!("{} {} {}", at[0], at[1], at[2])),
            );
            local_apply(client, host, |w| w.origin = at, msg)
        }
        "rotate" => {
            let msg = tr0("msg.local_rotated", "Client build rotated 90 degrees.");
            local_apply(client, host, |w| w.rotation = (w.rotation + 1) % 4, msg)
        }
        "mirror" => {
            // Three states, not four: `Mirror` has None / LeftRight / FrontBack, and `% 4` sent
            // the fourth tap to index 3, which `transform()` folds back to None — so every
            // fourth `/schemlocal mirror` silently did nothing and the cycle looked broken.
            // The next state is named, so the axis is never a guess.
            let next = match lock(client).local_want.as_ref().map(|w| w.mirror) {
                Some(0) => Mirror::LeftRight,
                Some(1) => Mirror::FrontBack,
                _ => Mirror::None,
            };
            // Say which axis, not just "mirrored": the old line was the same sentence for
            // all three states, so the player could not tell None from a real flip.
            let msg = tr1(
                "msg.mirrored",
                "Mirror: %s.",
                crate::text::mirror_label(next),
            );
            local_apply(client, host, |w| w.mirror = (w.mirror + 1) % 3, msg)
        }
        _ => {
            let line = tr0("msg.local_usage",
                "Usage: /schemlocal load <file> | layer <y|here> | pos <x y z> | rotate | off",
            );
            let _ = host.chat_line(colored(line, YELLOW));
            Some(0)
        }
    }
}

fn client_command(
    client: &Arc<Mutex<ClientHolo>>,
    host: &mut dyn ClientHost,
    reload: bool,
    clear: bool,
) -> Option<i32> {
    if reload || clear {
        let mut st = lock(client);
        st.failed = None;
        if reload {
            st.clear_geometry();
        } else {
            st.bump_epoch();
            st.stats = FrameStats::default();
        }
        drop(st);
        let line = if reload {
            tr0(
                "msg.client_holo_reloaded",
                "Hologram client cache will reload on the next tick.",
            )
        } else {
            tr0("msg.client_holo_cleared", "Hologram section cache cleared.")
        };
        let _ = host.chat_line(colored(line, GREEN));
        return Some(1);
    }

    let st = lock(client);
    let channel = host.has_channel(&payload_id());
    let dir = st
        .config_dir
        .as_ref()
        .map(|p| p.join("schematics").display().to_string())
        .unwrap_or_else(|| schematics_dir(host).display().to_string());
    let mut lines = vec![heading(tr0(
        "msg.client_holo_header",
        "Litematica Hologram - client diagnostics",
    ))];
    let state = match st.sync.as_ref().filter(|s| s.active) {
        Some(sync) => tr6(
            "msg.client_holo_state",
            "File: %s | Mode: %s | Layer: %s | Dim: %s (here: %s) | Radius: %s",
            s(&sync.file_name),
            holo_mode_label(sync.mode()),
            layer_label(sync.layer()),
            s(short_dim(&sync.dimension)),
            s(short_dim(host.dimension())),
            s(effective_radius(sync, st.cached_prefs)),
        ),
        None => tr0("msg.client_holo_inactive", "No active server hologram snapshot on this client."),
    };
    lines.push(state);
    let indexed = st.index.as_ref().map_or(0, |i| i.indexed);
    let resolved = st.slots.iter().filter(|sl| sl.model.is_some()).count();
    let truncated = st.index.as_ref().is_some_and(|i| i.truncated);
    lines.push(tr6(
        "msg.client_holo_cache",
        "Channel: %s | Indexed cells: %s | Models: %s/%s | Cached sections: %s | Index capped: %s",
        s(if channel { "yes" } else { "no" }),
        s(indexed),
        s(resolved),
        s(st.slots.len()),
        s(st.sections.len()),
        s(if truncated { "yes" } else { "no" }),
    ));
    let f = st.stats;
    lines.push(tr4(
        "msg.client_holo_frame",
        "Last frame: %s sections, %s ghost copies, %s overlay quads (cap hit: %s)",
        s(f.sections),
        s(f.models),
        s(f.quads),
        s(if f.truncated { "yes" } else { "no" }),
    ));
    if let Some((_, kind, fail_dir, _)) = &st.failed {
        let why = match kind {
            LoadFailure::MissingFile => "missing file",
            LoadFailure::HashMismatch => "different file bytes",
            LoadFailure::Parse(e) => e.as_str(),
        };
        lines.push(colored(
            tr2("msg.client_holo_error", "Client load issue: %s (%s)", s(why), s(fail_dir)),
            RED,
        ));
    } else if truncated {
        lines.push(colored(
            tr0(
                "msg.client_holo_truncated",
                "Very large schematic: ghost indexing stopped at its cell cap; materials/HUD are complete.",
            ),
            YELLOW,
        ));
    }
    lines.push(tr1("msg.client_holo_dir", "Client schematics folder: %s", s(&dir)));
    lines.push(row(vec![
        run_button(
            tr0("msg.client_holo_reload_btn", "[Reload client cache]"),
            "/schemholo reload".into(),
            AQUA,
        ),
        run_button(
            tr0("msg.client_holo_panel_btn", "[Hologram controls]"),
            "/schem holo".into(),
            GOLD,
        ),
        run_button(tr0("msg.ctl_info", "[Info]"), "/schem".into(), GRAY),
    ]));
    drop(st);
    let n = lines.len() as i32;
    for line in lines {
        let _ = host.chat_line(line);
    }
    Some(n)
}

pub fn holo_mode_label(mode: HoloMode) -> Text {
    match mode {
        HoloMode::Layer => tr0("settings.holo_mode.layer", "Follow layer"),
        HoloMode::All => tr0("settings.holo_mode.all", "All layers"),
        HoloMode::Off => tr0("settings.holo_mode.off", "Off"),
    }
}

pub fn placed_style_label(style: PlacedStyle) -> Text {
    match style {
        PlacedStyle::Faint => tr0("settings.holo_placed.faint", "Faint green"),
        PlacedStyle::Hidden => tr0("settings.holo_placed.hidden", "Hidden"),
    }
}

/// One-line legend matching Litematica's five verifier colors.
pub fn legend_line() -> Text {
    let c = crate::holo_core::HoloColors::default();
    let chips = [
        (tr0("msg.holo_leg_missing", "[Missing]"), c.missing),
        (tr0("msg.holo_leg_wrong_block", "[Wrong block]"), c.wrong_block),
        (tr0("msg.holo_leg_wrong_state", "[Wrong state]"), c.wrong_state),
        (tr0("msg.holo_leg_extra", "[Extra]"), c.extra),
        (tr0("msg.holo_leg_placed", "[Placed]"), c.placed),
    ];
    let mut out = tr0("msg.holo_legend", "Colors:");
    for (mut t, hex) in chips {
        t.style.color = Some(format!("#{:06X}", hex & 0x00FF_FFFF));
        out = out.append(s(" ")).append(t);
    }
    out
}

pub fn info_summary(session: &Session, prefs: Prefs) -> Text {
    let mut text = format!(
        "mode={} tint={} frame={} placed={} alpha={}% r={}",
        match session.effective_holo_mode(prefs) {
            HoloMode::Layer => "layer",
            HoloMode::All => "all",
            HoloMode::Off => "off",
        },
        match session.effective_holo_tint(prefs) {
            TintMode::Models => "models",
            TintMode::Balanced => "balanced",
            TintMode::Full => "full",
        },
        match session.effective_holo_frame(prefs) {
            FrameMode::Off => "off",
            FrameMode::Layer => "layer",
            FrameMode::Box => "box",
        },
        match session.effective_holo_placed(prefs) {
            PlacedStyle::Faint => "faint",
            PlacedStyle::Hidden => "hidden",
        },
        session.effective_holo_alpha(prefs),
        session.effective_holo_radius(prefs),
    );
    if session.holo_mode_override.is_some()
        || session.holo_placed_override.is_some()
        || session.holo_tint_override.is_some()
        || session.holo_frame_override.is_some()
        || session.holo_alpha_override.is_some()
        || session.holo_radius_override.is_some()
    {
        let _ = write!(text, " (session)");
    }
    tr5(
        "msg.info_holo",
        "Hologram: %s | Tint %s | Frame %s | Placed %s | Overlay %s%",
        holo_mode_label(session.effective_holo_mode(prefs)),
        tint_mode_label(session.effective_holo_tint(prefs)),
        frame_mode_label(session.effective_holo_frame(prefs)),
        placed_style_label(session.effective_holo_placed(prefs)),
        s(prefs.holo_overlay_alpha),
    )
    .append(colored(s(format!(" ({text})")), WHITE))
}

#[cfg(test)]
mod tests {
    use super::*;
    use schem_core::schematic::{Metadata, Region, Schematic};

    fn sample_sync() -> HoloSync {
        HoloSync {
            active: true,
            file_name: "demo.litematic".into(),
            dimension: "minecraft:overworld".into(),
            source_hash: 7,
            load_id: 3,
            origin: [16, 64, -16],
            rotation: 0,
            mirror: 0,
            layer_kind: 0,
            layer_a: 0,
            layer_b: 0,
            holo_mode: HoloMode::Layer as u8,
            placed_mode: PlacedStyle::Faint as u8,
            tint_mode: TintMode::Balanced as u8,
            frame_mode: FrameMode::Box as u8,
            easy_on: true,
            easy_hold: true,
            easy_floating: false,
            easy_reach: 45,
            focus_y: 70,
            alpha_override: 0,
            radius_override: 0,
            refresh: 1,
            full: false,
            dirty: Vec::new(),
            chunks: Vec::new(),
        }
    }

    fn put_empty_section(st: &mut ClientHolo, sec: [i32; 3]) {
        let key = SectionKey {
            epoch: st.epoch,
            layer: LayerMode::All,
            mode: HoloMode::All,
            placed: PlacedStyle::Faint,
            tint: TintMode::Full,
            alpha: 60,
            prefs_sig: 0,
        };
        st.sections.insert(sec, CachedSection::empty(key, st.tick));
    }

    #[test]
    fn sync_transitions_reload_geometry_only_when_geometry_changes() {
        let mut st = ClientHolo {
            sync: Some(sample_sync()),
            loaded_geom: Some(sample_sync()),
            slots: vec![SlotInfo::default()],
            ..ClientHolo::default()
        };
        put_empty_section(&mut st, [1, 4, -1]);

        let mut layer = sample_sync();
        layer.layer_kind = 1;
        layer.layer_a = 64;
        layer.layer_b = 64;
        layer.holo_mode = HoloMode::All as u8;
        layer.refresh = 2;
        st.apply_sync(layer.clone());
        assert!(st.loaded_geom.is_some(), "layer change must not re-read file");
        assert_eq!(st.slots.len(), 1);

        // Reloading the exact same file + origin with a new load_id is a fresh geometry load.
        let mut reloaded = layer.clone();
        reloaded.load_id = 4;
        st.apply_sync(reloaded);
        assert!(st.loaded_geom.is_none());
        assert!(st.slots.is_empty());
        assert!(st.sections.is_empty());

        st.apply_sync(HoloSync::cleared("minecraft:overworld".into(), 5));
        assert!(st.sync.is_some_and(|s| !s.active));
        assert_eq!(st.stats, FrameStats::default());
    }

    #[test]
    fn dimension_replacement_keeps_sync_while_disconnect_clears_it() {
        let mut st = ClientHolo::default();
        st.level_load("minecraft:overworld");
        st.apply_sync(sample_sync());
        // Starling order: load(new) fires before unload(old).
        st.level_load("minecraft:the_nether");
        st.level_unload("minecraft:overworld");
        assert!(st.sync.as_ref().is_some_and(|s| s.active));
        assert_eq!(st.active_level.as_deref(), Some("minecraft:the_nether"));
        // Returning to the overworld re-arms it; unloading the current level is a disconnect.
        st.level_load("minecraft:overworld");
        assert!(st.sync.as_ref().is_some_and(|s| s.active));
        st.level_unload("minecraft:overworld");
        assert!(st.sync.is_none());
        assert!(st.active_level.is_none());
    }

    #[test]
    fn dirty_positions_chunks_and_overflow_stay_bounded() {
        let mut st = ClientHolo::default();
        st.apply_sync(sample_sync());
        put_empty_section(&mut st, [1, 4, -1]);
        put_empty_section(&mut st, [2, 4, -1]);
        st.mark_server_pos("minecraft:the_nether", [16, 64, -16]);
        assert!(st.dirty.is_empty(), "other dimension ignored");
        st.mark_server_pos("minecraft:overworld", [31, 64, -16]);
        assert!(st.dirty.contains(&[1, 4, -1]));
        assert!(st.dirty.contains(&[2, 4, -1]));

        st.dirty.clear();
        st.mark_chunk("minecraft:overworld", [1, -1]);
        assert_eq!(st.dirty.len(), 1);
        assert!(st.dirty.contains(&[1, 4, -1]));

        st.dirty.clear();
        for x in 0..600 {
            st.sections.insert([x, 20, 0], CachedSection::empty(SectionKey::default(), 0));
            st.mark_dirty_key([x, 20, 0]);
        }
        assert!(st.dirty.len() <= MAX_DIRTY_KEYS);
    }

    #[test]
    fn dirty_sections_stay_drawable_and_local_rebuild_suppresses_server_echo() {
        let prefs = Prefs::default();
        let sync = sample_sync();
        let mut st = ClientHolo {
            sync: Some(sync.clone()),
            loaded_geom: Some(sync.clone()),
            ..ClientHolo::default()
        };
        let key = SectionKey {
            epoch: st.epoch,
            layer: sync.layer(),
            mode: sync.mode(),
            placed: sync.placed(),
            tint: sync.tint(),
            alpha: effective_alpha(&sync, prefs),
            prefs_sig: 0,
        };
        st.sections.insert([1, 4, -1], CachedSection::empty(key, 0));
        st.sections.insert([2, 4, -1], CachedSection::empty(key, 0));

        // Remote client: prediction / packet marks both seam sections and tracks them locally.
        st.mark_local_pos("minecraft:overworld", [31, 64, -16]);
        assert!(st.dirty.contains(&[1, 4, -1]) && st.dirty.contains(&[2, 4, -1]));
        assert_eq!(st.local_pending.len(), 2);
        for sec in [[1, 4, -1], [2, 4, -1]] {
            let cached = &st.sections[&sec];
            assert!(
                ClientHolo::section_drawable(&cached.key, &key),
                "dirty section must keep drawing its prebuilt batches until atomically swapped"
            );
        }

        // Section [1, 4, -1] finishes rebuilding first; [2, 4, -1] is still locally pending.
        st.dirty.remove(&[1, 4, -1]);
        st.note_rebuilt([1, 4, -1]);
        assert!(st.local_rebuilt.contains_key(&[1, 4, -1]));
        st.tick += 4;
        let mut echo = sync.clone();
        echo.refresh = 2;
        echo.dirty = vec![[31, 64, -16]];
        st.apply_sync(echo);
        assert!(
            !st.dirty.contains(&[1, 4, -1]),
            "server echo of an already-rebuilt local edit must not dirty it a second time"
        );
        assert!(st.dirty.contains(&[2, 4, -1]));

        // Once the echo window passes, a later server edit refreshes normally.
        st.tick += ECHO_SUPPRESS_TICKS + 1;
        st.mark_server_pos("minecraft:overworld", [30, 64, -16]);
        assert!(st.dirty.contains(&[1, 4, -1]));
        st.bump_epoch();
        assert!(st.local_pending.is_empty() && st.local_rebuilt.is_empty());
        assert!(!ClientHolo::section_drawable(&key, &SectionKey { epoch: st.epoch, ..key }));
    }

    #[test]
    fn integrated_server_sync_dirties_immediately_without_local_tracking() {
        let mut st = ClientHolo::default();
        st.apply_sync(sample_sync());
        put_empty_section(&mut st, [1, 4, -1]);
        let mut edit = sample_sync();
        edit.refresh = 2;
        edit.dirty = vec![[20, 64, -16]];
        st.apply_sync(edit);
        assert!(
            st.dirty.contains(&[1, 4, -1]),
            "singleplayer / LAN host receives edits only via HoloSync.dirty"
        );
        assert!(st.local_pending.is_empty());
        assert!(st.local_rebuilt.is_empty());
    }

    #[test]
    fn litematica_property_refinement_matches_verifier_semantics() {
        let stair = SchemState::new(
            "minecraft:oak_stairs",
            &[("facing", "north"), ("half", "bottom"), ("shape", "straight"), ("waterlogged", "false")],
        );
        let turned = "minecraft:oak_stairs[facing=east,half=bottom,shape=straight,waterlogged=false]";
        let connected = "minecraft:oak_stairs[facing=north,half=bottom,shape=inner_left,waterlogged=true]";
        assert_eq!(
            refine_same_block(&stair, Some(turned), false, CellVis::WrongState),
            CellVis::WrongState
        );
        assert_eq!(
            refine_same_block(&stair, Some(connected), false, CellVis::WrongState),
            CellVis::Correct
        );
        let lamp = SchemState::new("minecraft:redstone_lamp", &[("lit", "false")]);
        assert_eq!(
            refine_same_block(
                &lamp,
                Some("minecraft:redstone_lamp[lit=true]"),
                false,
                CellVis::WrongState
            ),
            CellVis::Correct
        );
        let slab = SchemState::new("minecraft:oak_slab", &[("type", "bottom")]);
        assert_eq!(
            refine_same_block(
                &slab,
                Some("minecraft:oak_slab[type=top]"),
                false,
                CellVis::WrongState
            ),
            CellVis::WrongState
        );
        assert_eq!(
            refine_same_block(&slab, Some("not a state["), false, CellVis::WrongState),
            CellVis::WrongState
        );
        assert_eq!(
            refine_same_block(&slab, None, false, CellVis::Missing),
            CellVis::Missing
        );
    }

    #[test]
    fn guide_lines_and_region_section_scan_are_bounded() {
        let bounds = ([0, 64, 0], [47, 102, 35]);
        assert!(guide_lines(bounds, [0, 64, 0], LayerMode::Single(70), FrameMode::Off).is_empty());
        let layer_only = guide_lines(bounds, [0, 64, 0], LayerMode::Single(70), FrameMode::Layer);
        assert_eq!(layer_only.len(), 7, "one 4-edge ring at Y=70 + 3 origin axes");
        assert!(layer_only[..4].iter().all(|l| l.from[1] == 70.0 && l.to[1] == 70.0));
        let range_only = guide_lines(bounds, [0, 64, 0], LayerMode::Range(68, 70), FrameMode::Layer);
        assert_eq!(range_only.len(), 11);
        let all = guide_lines(bounds, [0, 64, 0], LayerMode::All, FrameMode::Box);
        assert_eq!(all.len(), 15, "12 box + 3 origin axes");
        let single = guide_lines(bounds, [0, 64, 0], LayerMode::Single(70), FrameMode::Box);
        assert_eq!(single.len(), 19, "12 box + 4 single-ring edges + 3 axes");
        assert!(all.iter().all(|l| l.width > 0.0 && l.width.is_finite()));

        let keys = sections_in_box([0, 64, 0], [47, 102, 35], [8.0, 64.0, 8.0], 64, 512);
        assert!(!keys.is_empty());
        assert!(keys.len() <= 512);
        assert!(keys.contains(&[0, 4, 0]));
        assert!(sections_in_box([0, 64, 0], [10, 64, 10], [0.0; 3], 64, 0).is_empty());
        let neg = sections_in_box([-32, -64, -32], [-1, -20, -1], [-16.0, -40.0, -16.0], 32, 64);
        assert!(neg.iter().all(|k| k[0] < 0 && k[1] < 0 && k[2] < 0));
    }

    #[test]
    fn overrides_and_labels_respect_ranges() {
        let prefs = Prefs::default();
        let mut sync = sample_sync();
        assert_eq!(effective_alpha(&sync, prefs), prefs.holo_alpha);
        assert_eq!(effective_radius(&sync, prefs), prefs.holo_radius);
        sync.alpha_override = 60;
        sync.radius_override = 256;
        assert_eq!(effective_alpha(&sync, prefs), 60);
        assert_eq!(effective_radius(&sync, prefs), 256);
        let _ = holo_mode_label(HoloMode::Layer);
        let _ = placed_style_label(PlacedStyle::Faint);
        let _ = legend_line();
    }

    #[test]
    fn extra_probe_requires_explicit_region_air_not_void_or_non_air() {
        let region = Region::from_fn("r", [0, 0, 0], [3, 1, 1], |[x, _, _]| match x {
            0 => SchemState::new("minecraft:stone", &[]),
            1 => SchemState::air(),
            _ => SchemState::new("minecraft:structure_void", &[]),
        });
        let schem = Schematic {
            version: 7,
            data_version: 4671,
            metadata: Metadata::default(),
            regions: vec![region],
        };
        let p = Placement::new("air.litematic".into(), schem, [10, 64, 10]).unwrap();
        let index = SectionPlan::build(&p);
        assert!(!wants_air_cell(&p, [10, 64, 10]), "stone is not air");
        assert!(wants_air_cell(&p, [11, 64, 10]), "explicit region air counts");
        assert!(!wants_air_cell(&p, [12, 64, 10]), "structure_void leaves anything allowed");
        assert!(!wants_air_cell(&p, [13, 64, 10]), "outside every region");
        // Air and structure_void are never interned into the render palette or section buckets.
        assert!(index.palette.iter().all(|st| !st.is_air() && !st.is_void()));
        assert!(
            !index
                .sections
                .values()
                .any(|cells| cells.iter().any(|c| c.pos == [11, 64, 10]))
        );
    }

    #[test]
    fn section_cells_are_sorted_for_cross_section_binary_search() {
        let region = Region::from_fn("r", [0, 0, 0], [18, 2, 3], |[x, y, z]| {
            if (x + y + z) % 2 == 0 {
                SchemState::new("minecraft:stone", &[])
            } else {
                SchemState::air()
            }
        });
        let schem = Schematic {
            version: 7,
            data_version: 4671,
            metadata: Metadata::default(),
            regions: vec![region],
        };
        let p = Placement::new("sort.litematic".into(), schem, [-8, 64, -8]).unwrap();
        let index = SectionPlan::build(&p);
        assert!(index.sections.len() >= 2, "placement crosses x=0 and z=0 seams");
        for cells in index.sections.values() {
            assert!(cells.windows(2).all(|w| w[0].pos < w[1].pos));
        }
        let active = BTreeMap::new();
        let probe = [15, 64, -8];
        let found = neighbor_slot(&index, &active, probe, 5, HoloMode::All, LayerMode::All);
        if let Some(slot) = found {
            let cells = &index.sections[&[1, 4, -1]];
            let i = cells.binary_search_by_key(&[16, 64, -8], |c| c.pos).unwrap();
            assert_eq!(cells[i].slot, slot);
        }
    }
    fn local_sample_want() -> LocalWant {
        LocalWant {
            file_name: "demo.litematic".into(),
            origin: [10, 70, -4],
            rotation: 0,
            mirror: 0,
            layer_kind: 0,
            layer_a: 3,
            layer_b: 3,
            revision: 5,
            stamp: Some((1200, 1_700_000_000)),
            source_hash: 0xAB,
        }
    }

    #[test]
    fn local_want_never_enables_easy_place_and_keeps_what_it_was_told() {
        // A server without this mod cannot answer a placement request: the hand must stay
        // vanilla, even if the player has Easy Place switched on in their own settings.
        let prefs = Prefs {
            easy_place_default: true,
            ..Prefs::default()
        };
        let want = local_sample_want();
        let sync = want.snapshot("minecraft:overworld", prefs);
        assert!(sync.active);
        assert!(!sync.easy_on, "client-only builds never take over the hand");
        assert!(!sync.easy_hold, "and never hold-to-build");
        assert!(sync.full, "a local snapshot rebuilds the whole cache at once");
        assert_eq!(sync.file_name, "demo.litematic");
        assert_eq!(sync.origin, [10, 70, -4]);
        assert_eq!(sync.source_hash, 0xAB);
        assert_eq!(sync.load_id, 5);
        assert_eq!(sync.layer_a, 3);
        // The load default draws every layer, so a lone player sees the whole ghost.
        assert_eq!(sync.layer(), LayerMode::All);
    }

    #[test]
    fn local_want_snapshot_is_stable_so_the_ghost_is_not_rebuilt_every_tick() {
        let want = local_sample_want();
        let prefs = Prefs::default();
        let a = want.snapshot("minecraft:overworld", prefs);
        let b = want.snapshot("minecraft:overworld", prefs);
        assert!(a.same_geometry(&b));
        assert_eq!(a.source_hash, b.source_hash);
        // A new file on disk bumps the revision, which must invalidate the cached geometry.
        let mut edited = want.clone();
        edited.revision = 6;
        edited.source_hash = 0xCD;
        let c = edited.snapshot("minecraft:overworld", prefs);
        assert!(!a.same_geometry(&c));
    }

    #[test]
    fn schemlocal_alone_is_registered_so_a_player_never_types_a_path() {
        // The one-tap list is the whole usability fix: `/schemlocal` with no argument must be a
        // real usage, and its executor must be the `list` action, not the usage error.
        let src = include_str!("holo.rs");
        assert!(src.contains(r#"("schemlocal", "list")"#));
        assert!(src.contains("\"list\" => local_list(host)"));
        // Every listed row must load through this command, never the server-only /schem load.
        assert!(src.contains(r#"format!("/schemlocal load {}""#));
    }

    #[test]
    fn a_missing_file_still_tells_the_player_the_exact_folder() {
        // "not found" on its own is useless: the folder lives under Android/data and its name
        // differs per build. Both failure paths must route through the folder-printing reply.
        let src = include_str!("holo.rs");
        assert!(src.contains("fn local_missing_file(host: &mut dyn ClientHost, name: &str)"));
        // Count the two call sites, not this assertion: the test file is the source it reads.
        assert_eq!(src.matches("            local_missing_file(host, name);\n").count(), 2);
        assert!(src.contains("schematics_dir(host)"));
        // No stale advice: /schem list and /schem folder are server commands and do not exist
        // on the servers this command is for.
        let start = src.find("fn local_missing_file").unwrap_or(0);
        let body = &src[start..];
        let end = body.find("\n}\n").unwrap_or(body.len());
        let body = &body[..end];
        assert!(!body.contains("/schem list"));
        assert!(!body.contains("/schem folder"));
    }

}

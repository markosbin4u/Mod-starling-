//! Local-only waypoint navigation and touch dashboard.
#![deny(unsafe_code)]

use std::{fs, io::{self, Read}, path::{Path, PathBuf}, sync::{Arc, Mutex, MutexGuard, OnceLock}};
use mod_api::{ClientPacketEvent, PayloadBytes, PayloadId, PlayerLoggedInEvent, ServerHost,ClientPlayerCloneEvent, ClientPlayerLoggingInEvent, ClientPlayerLoggingOutEvent, SettingKey, SettingSpec, ClientHost, ClientTickPreEvent, Command, CommandArgumentValue, CommandInvocation, Hooks, KeyConflictContext, KeyRegistration, RenderGuiPostEvent, RegisterClientCommandsEvent, Registrar, RegistrationContext, ScreenInitPostEvent, SubmitCustomGeometryEvent, Text};

mod core;
mod panel;
mod trail;
mod icons;
mod world;
use core::{COLORS, DEATH_ID, Mark};
const ID: &str = "waylight";
const EDITOR: &str = "waylight_editor";
const LOCAL_PROFILE_CHANNEL: &str = "waylight:local_profile_v1";
static LOCAL_PROFILE: Mutex<Option<(u128, String)>> = Mutex::new(None);
const LIMIT: u64 = 64 * 1024;

fn tr(key: &str, fallback: &str, args: Vec<Text>) -> Text {
    Text::translate_with_fallback(format!("{ID}.{key}"), fallback, args)
}
fn words(key: &str, fallback: &str) -> Text { tr(key, fallback, vec![]) }
fn world_profile_key(path: &Path) -> String {
    // Stable across launches; never use randomized HashMap hashing or the display name.
    let hash = path.as_os_str().as_encoded_bytes().iter().fold(
        0x6c62272e07bb014262b821756295c58du128,
        |hash, byte| (hash ^ u128::from(*byte)).wrapping_mul(0x0000000001000000000000000000013bu128),
    );
    format!("{hash:032x}")
}
fn profile_hint() -> Text { words("profile_required", "Choose a save: /waypoint profile my_world") }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(|error| error.into_inner()) }

struct State {
    path: Option<PathBuf>,
    marks: Vec<Mark>,
    tracked: Option<u32>,
    muted: bool,
    error: bool,
    beams: bool,
    death_enabled: bool,
    marker_scale: f32,
    cap: usize,
    reduce: bool,
    scenery: bool,
    always_track: bool,
    aim_distance: bool,
    tracked_only: bool,
    last_player: Option<(u128, String, [i32; 3])>,
    world: world::World,
    dashboard: Option<std::sync::Weak<Mutex<panel::View>>>,
    editing: Option<u32>,
}
impl Default for State {
    fn default() -> Self {
        Self { path: None, marks: vec![], tracked: None, muted: false, error: false, beams: true, death_enabled: true, marker_scale: 0.0058, cap: 5, reduce: false, scenery: true, always_track: true, aim_distance: false, tracked_only: false, last_player: None, world: world::World::default(), dashboard: None, editing: None }
    }
}
impl State {
    fn clear_session(&mut self) {
        self.path = None;
        self.marks.clear();
        self.tracked = None;
        self.muted = false;
        self.error = false;
        self.last_player = None;
        self.world = world::World::default();
        self.dashboard = None;
        self.editing = None;
    }
    fn load(&mut self, host: &dyn ClientHost, profile: &str) -> bool {
        self.load_path(host.config_dir().join(ID).join(format!("{profile}.txt")))
    }
    fn load_path(&mut self, path: PathBuf) -> bool {
        let loaded = read_marks(&path);
        if let Ok(marks) = loaded {
            self.path = Some(path);
            self.last_player = None;
            self.editing = None;
            self.marks = marks;
            self.tracked = None;
            self.world = world::World::default();
            self.error = false;
            true
        } else {
            // Never overwrite a malformed file, and never replace a valid profile on a failed switch.
            if self.path.is_none() { self.path = Some(path); self.error = true; }
            false
        }
    }
    fn change(&mut self, edit: impl FnOnce(&mut Vec<Mark>) -> bool) -> bool {
        let Some(path) = &self.path else { return false };
        if self.error { return false; }
        let mut draft = self.marks.clone();
        if !edit(&mut draft) { return false; }
        if write_marks(path, &draft).is_err() { return false; }
        self.marks = draft;
        if self.tracked.is_some_and(|id| !self.marks.iter().any(|m| m.id == id && m.visible)) {
            self.tracked = None;
        }
        true
    }
    fn add(&mut self, host: &dyn ClientHost, name: Option<&str>) -> Option<u32> {
        self.add_styled(host, name, None)
    }
    fn add_styled(&mut self, host: &dyn ClientHost, name: Option<&str>, style: Option<(usize, usize, bool)>) -> Option<u32> {
        self.path.as_ref()?;
        let pos = host.local_player()?.entity().position(host)?;
        if pos.iter().any(|v| !v.is_finite() || v.abs() >= 30_000_000.0) { return None; }
        let pos = pos.map(|v| v.floor() as i32);
        let dimension = host.dimension().to_string();
        if dimension.is_empty() || dimension.len() > 128 || dimension.chars().any(char::is_control) { return None; }
        let id = (1..=core::MAX_MARKS as u32).find(|id| !self.marks.iter().any(|m| m.id == *id))?;
        let name = match name {
            Some(value) => { let name = core::clean_name(value); if name.is_empty() { return None; } name }
            None => format!("#{id}"),
        };
        let (color, icon, favorite) = style.unwrap_or(((id as usize - 1) % 6, 0, false));
        if self.change(|marks| { marks.push(Mark { id, dimension, name, pos, color, visible: true, icon, favorite }); true }) {
            self.tracked = Some(id);
            Some(id)
        } else { None }
    }
}

fn read_marks(path: &Path) -> io::Result<Vec<Mark>> {
    let file = match fs::File::open(path) {
        Ok(file) => file,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(error) => return Err(error),
    };
    let mut content = String::new();
    file.take(LIMIT + 1).read_to_string(&mut content)?;
    if content.len() as u64 > LIMIT { return Err(io::ErrorKind::InvalidData.into()); }
    core::decode(&content).ok_or_else(|| io::ErrorKind::InvalidData.into())
}
fn write_marks(path: &Path, marks: &[Mark]) -> io::Result<()> {
    let parent = path.parent().ok_or(io::ErrorKind::InvalidInput)?;
    fs::create_dir_all(parent)?;
    let temp = path.with_extension("tmp");
    fs::write(&temp, core::encode(marks))?;
    fs::rename(temp, path)
}

#[derive(Default)]
pub struct Waylight { state: Arc<Mutex<State>>, beams: OnceLock<SettingKey>, death: OnceLock<SettingKey>, compact: OnceLock<SettingKey>, aim_distance: OnceLock<SettingKey>, tracked_only: OnceLock<SettingKey>, marker_size: OnceLock<SettingKey>, marker_cap: OnceLock<SettingKey>, reduce: OnceLock<SettingKey>, scenery: OnceLock<SettingKey>, always_track: OnceLock<SettingKey> }

#[mod_api::sunrise_mod]
impl Hooks for Waylight {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        r.payload_handlers().registrar("1").play_raw(PayloadId(LOCAL_PROFILE_CHANNEL.into()), None);
        r.register_key_mapping(KeyRegistration::new("panel", "key.keyboard.k")
            .label("waylight.key.panel").category("waylight.key.category").context(KeyConflictContext::InGame));
        for (slot, id, label, tooltip, default) in [
            (&self.beams, "beams", "waylight.settings.beams", "waylight.settings.beams.tip", true),
            (&self.death, "death", "waylight.settings.death", "waylight.settings.death.tip", true),
            (&self.scenery, "scenery", "waylight.settings.scenery", "waylight.settings.scenery.tip", true),
            (&self.reduce, "reduce", "waylight.settings.reduce", "waylight.settings.reduce.tip", false),
            (&self.always_track, "always_track", "waylight.settings.always_track", "waylight.settings.always_track.tip", true),
            (&self.aim_distance, "aim_distance", "waylight.settings.aim_distance", "waylight.settings.aim_distance.tip", false),
            (&self.tracked_only, "tracked_only", "waylight.settings.tracked_only", "waylight.settings.tracked_only.tip", false),
        ] {
            if let Ok(key) = r.register_setting(SettingSpec::toggle(id, label, default).tooltip(tooltip)) {
                let _ = slot.set(key);
            }
        }
        let sizes = ["waylight.settings.size.auto", "waylight.settings.size.small", "waylight.settings.size.medium", "waylight.settings.size.large"];
        if let Ok(key) = r.register_setting(SettingSpec::choice("marker_size", "waylight.settings.size", sizes, 0).tooltip("waylight.settings.size.tip")) {
            let _ = self.marker_size.set(key);
        }
        // Read the existing toggle without writing or resetting the player's setting.
        if let Ok(key) = r.register_setting(SettingSpec::toggle("compact", "waylight.settings.compact", true)) {
            let _ = self.compact.set(key);
            let _ = r.show_setting_when_choice("compact", "marker_size", 0);
        }
        let caps = ["waylight.settings.cap.three", "waylight.settings.cap.five", "waylight.settings.cap.eight"];
        if let Ok(key) = r.register_setting(SettingSpec::choice("marker_cap", "waylight.settings.cap", caps, 1).tooltip("waylight.settings.cap.tip")) {
            let _ = self.marker_cap.set(key);
        }
    }
    fn register_client_commands(&self, _: &mut dyn ClientHost, ev: &mut RegisterClientCommandsEvent<'_>) {
        ev.commands.push(Command::new("waypoint").executes_client(|host, _| Some(i32::from(host.mod_screen_open(ID)))));
        for (usage, action) in [("waypoint add <name:string>", "add"), ("waypoint rename <name:string>", "rename"), ("waypoint profile <name:string>", "profile")] {
            let shared = Arc::clone(&self.state);
            ev.commands.push(Command::new(usage).executes_client(move |host, cmd| {
                Some(run_command(&shared, host, cmd, action))
            }));
        }
    }
    fn player_logged_in(&self, host: &mut dyn ServerHost, ev: &mut PlayerLoggedInEvent<'_>) {
        let Some(player) = host.player(ev.player) else { return };
        if !player.is_singleplayer_owner(host) { return; }
        let Some(folder) = host.world_dir() else { return };
        // Only an opaque local profile key goes over the integrated connection.
        let key = world_profile_key(&folder);
        *lock(&LOCAL_PROFILE) = Some((ev.player, key.clone()));
        if player.send_payload(host, &PayloadId(LOCAL_PROFILE_CHANNEL.into()), PayloadBytes(key.into_bytes())).is_err() {
            lock(&LOCAL_PROFILE).take();
        }
    }
    fn client_packet(&self, host: &mut dyn ClientHost, ev: &mut ClientPacketEvent<'_>) {
        let Some(payload) = &ev.packet.custom_payload else { return };
        if payload.channel != LOCAL_PROFILE_CHANNEL || payload.data.len() != 32 { return; }
        let Some(player) = host.local_player() else { return };
        let mut pending = lock(&LOCAL_PROFILE);
        if !pending.as_ref().is_some_and(|(uuid, key)| *uuid == player.uuid() && key.as_bytes() == payload.data) { return; }
        let Some((_, key)) = pending.take() else { return };
        drop(pending);
        let mut state = lock(&self.state);
        if state.path.is_none() {
            state.load_path(host.config_dir().join(ID).join("worlds").join(format!("{key}.txt")));
        }
    }
    fn client_player_logging_in(&self, _: &mut dyn ClientHost, _: &mut ClientPlayerLoggingInEvent) {
        lock(&self.state).clear_session();
    }
    fn client_player_logging_out(&self, _: &mut dyn ClientHost, _: &mut ClientPlayerLoggingOutEvent) {
        lock(&LOCAL_PROFILE).take();
        lock(&self.state).clear_session();
    }
    fn client_tick_pre(&self, host: &mut dyn ClientHost, _: &mut ClientTickPreEvent) {
        let Some(player) = host.local_player() else {
            let mut state = lock(&self.state);
            state.last_player = None;
            state.world = world::World::default();
            return;
        };
        {
            let mut state = lock(&self.state);
            state.beams = self.beams.get().and_then(|&key| host.setting_bool(key).ok()).unwrap_or(true);
            state.death_enabled = self.death.get().and_then(|&key| host.setting_bool(key).ok()).unwrap_or(true);
            let legacy = self.compact.get().and_then(|&key| host.setting_bool(key).ok()).unwrap_or(true);
            let size = self.marker_size.get().and_then(|&key| host.setting_choice(key).ok()).unwrap_or(0);
            state.marker_scale = match size { 1 => 0.0058, 2 => 0.0070, 3 => 0.0083, _ if !legacy => 0.0070, _ => 0.0058 };
            state.cap = match self.marker_cap.get().and_then(|&key| host.setting_choice(key).ok()) { Some(0) => 3, Some(2) => 8, _ => 5 };
            state.scenery = self.scenery.get().and_then(|&key| host.setting_bool(key).ok()).unwrap_or(true);
            state.reduce = self.reduce.get().and_then(|&key| host.setting_bool(key).ok()).unwrap_or(false);
            state.always_track = self.always_track.get().and_then(|&key| host.setting_bool(key).ok()).unwrap_or(true);
            state.aim_distance = self.aim_distance.get().and_then(|&key| host.setting_bool(key).ok()).unwrap_or(false);
            state.tracked_only = self.tracked_only.get().and_then(|&key| host.setting_bool(key).ok()).unwrap_or(false);
            let dim = host.dimension();
            if let Some(pos) = player.entity().position(host).filter(|p| p.iter().all(|v| v.is_finite() && v.abs() < 30_000_000.0)) {
                state.last_player = Some((player.uuid(), dim.into(), pos.map(|v| v.floor() as i32)));
            }
            if let Some(eye) = host.camera().map(|cam| cam.position).or_else(|| host.camera_entity().and_then(|entity| entity.eye_position(host))) {
                let mut world = std::mem::take(&mut state.world);
                world.tick(host,&state,eye);
                state.world = world;
            }
        }
        panel::tick(host,&self.state);
        if let Ok(key) = host.mod_key_mapping(ID, "panel")
            && key.consume_click(host) == Ok(true)
        { let _ = host.mod_screen_open(ID); }
    }
    fn client_player_clone(&self, _: &mut dyn ClientHost, ev: &mut ClientPlayerCloneEvent) {
        if !ev.died { return; }
        let mut state = lock(&self.state);
        let Some((uuid, dimension, pos)) = state.last_player.take() else { return };
        if !state.death_enabled || uuid != ev.uuid { return; }
        if state.change(|marks| {
            marks.retain(|mark| mark.id != DEATH_ID);
            marks.push(Mark { id: DEATH_ID, dimension, pos, name: "RIP".into(), color: 6, visible: true, icon: 6, favorite: false });
            true
        }) { state.tracked = Some(DEATH_ID); }
    }
    fn screen_init_post(&self, host: &dyn ClientHost, ev: &mut ScreenInitPostEvent<'_>) {
        if ev.screen.mod_screen == Some(ID) {
            panel::mount(host, Arc::clone(&self.state), [ev.screen.rect[2], ev.screen.rect[3]], ev.widgets);
        } else if ev.screen.mod_screen == Some(EDITOR) {
            panel::mount_editor(host, Arc::clone(&self.state), [ev.screen.rect[2], ev.screen.rect[3]], ev.widgets);
        }
    }
    fn submit_custom_geometry(&self, host: &dyn ClientHost, ev: &mut SubmitCustomGeometryEvent<'_>) {
        let state = lock(&self.state);
        state.world.render(&state,host,ev);
    }
    fn render_gui_post(&self, host: &dyn ClientHost, ev: &mut RenderGuiPostEvent<'_>) {
        world::edge_guidance(&lock(&self.state),host,ev);
    }
}

fn mark_icon(mark: &Mark) -> usize { if mark.id == DEATH_ID { 6 } else { mark.icon } }
fn mark_rgb(mark: &Mark) -> u32 { COLORS[if mark.id == DEATH_ID { 6 } else { mark.color }] }

fn distance_text(d: f64) -> Text {
    let (km,value) = core::display_distance(d);
    if km { tr("kilometers","%s km",vec![Text::literal(value)]) }
    else { tr("meters","%s m",vec![Text::literal(value)]) }
}

fn mark_name(mark: &Mark) -> Text {
    if mark.id == DEATH_ID && mark.name == "RIP" { words("last_death", "Last death") } else { Text::literal(&mark.name) }
}

fn run_command(state: &Mutex<State>, host: &mut dyn ClientHost, cmd: &CommandInvocation, action: &str) -> i32 {
    let Some(CommandArgumentValue::String(name)) = cmd.argument("name") else { return 0 };
    let mut state = lock(state);
    if host.local_player().is_none() { return 0; }
    let ok = match action {
        "add" => state.add(host, Some(name)).is_some(),
        "profile" if core::profile_ok(name) => state.load(host, name),
        "rename" => {
            let name = core::clean_name(name);
            let target = state.tracked;
            !name.is_empty() && state.change(|marks| {
                if let Some(mark) = marks.iter_mut().find(|m| Some(m.id) == target) { mark.name = name; true } else { false }
            })
        }
        _ => false,
    };
    let needs_profile = state.path.is_none();
    drop(state);
    let msg = if !ok && needs_profile { profile_hint() } else if ok { words("saved", "Waypoint updated") } else { words("failed", "Not saved: check the profile, name or waypoint limit") };
    let _ = host.chat_line(msg);
    i32::from(ok)
}

#[cfg(test)]
mod session_tests {
    use super::*;
    #[test]
    fn folder_keys_are_stable_and_separate() {
        let a = Path::new("saves/A");
        assert_eq!(world_profile_key(a), world_profile_key(a));
        assert_ne!(world_profile_key(a), world_profile_key(Path::new("saves/B")));
        assert_eq!(world_profile_key(a).len(), 32);
    }
    #[test]
    fn entering_another_world_drops_profile_and_pending_actions() {
        let mut state = State {path: Some(PathBuf::from("default.txt")), tracked: Some(7), editing: Some(7), last_player: Some((0,"overworld".into(),[0;3])), ..State::default()};
        state.clear_session();
        assert!(state.path.is_none() && state.tracked.is_none() && state.editing.is_none() && state.last_player.is_none());
        assert!(state.marks.is_empty());
        assert!(!state.change(|_| panic!("must not edit with no selected profile")));
    }
}

//! Local-only waypoint navigation and touch dashboard.
#![deny(unsafe_code)]

use std::{fs, io::{self, Read}, path::{Path, PathBuf}, sync::{Arc, Mutex, MutexGuard, OnceLock}};
use mod_api::{ClipBlock, ClipFluid, ClipOutcome, CollisionContext, ClientPlayerCloneEvent, SettingKey, SettingSpec, ClientHost, ClientTickPreEvent, Command, CommandArgumentValue, CommandInvocation, Hooks, KeyConflictContext, KeyRegistration, NameTagOptions, RegisterClientCommandsEvent, Registrar, RegistrationContext, ScreenInitPostEvent, SubmitCustomGeometryEvent, Text, WorldDepth, WorldLine, WorldQuad};

mod core;
mod panel;
use core::{COLORS, DEATH_ID, ICONS, Mark};
const ID: &str = "waylight";
const LIMIT: u64 = 64 * 1024;

fn tr(key: &str, fallback: &str, args: Vec<Text>) -> Text {
    Text::translate_with_fallback(format!("{ID}.{key}"), fallback, args)
}
fn words(key: &str, fallback: &str) -> Text { tr(key, fallback, vec![]) }
fn lock<T>(value: &Mutex<T>) -> MutexGuard<'_, T> { value.lock().unwrap_or_else(|error| error.into_inner()) }

struct State {
    profile: String,
    path: Option<PathBuf>,
    marks: Vec<Mark>,
    tracked: Option<u32>,
    muted: bool,
    error: bool,
    beams: bool,
    death_enabled: bool,
    last_player: Option<(u128, String, [i32; 3])>,
    clear: Vec<(u32, [i32; 3])>,
    clear_dim: String,
}
impl Default for State {
    fn default() -> Self {
        Self { profile: "default".into(), path: None, marks: vec![], tracked: None, muted: false, error: false, beams: true, death_enabled: true, last_player: None, clear: vec![], clear_dim: String::new() }
    }
}
impl State {
    fn ensure(&mut self, host: &dyn ClientHost) {
        if self.path.is_none() {
            let profile = self.profile.clone();
            let _ = self.load(host, &profile);
        }
    }
    fn load(&mut self, host: &dyn ClientHost, profile: &str) -> bool {
        let path = host.config_dir().join(ID).join(format!("{profile}.txt"));
        let loaded = read_marks(&path);
        if let Ok(marks) = loaded {
            self.path = Some(path);
            self.profile = profile.into();
            self.marks = marks;
            self.tracked = None;
            self.clear.clear();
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
        self.ensure(host);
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
        if self.change(|marks| { marks.push(Mark { id, dimension, name, pos, color: (id as usize - 1) % COLORS.len(), visible: true, icon: 0 }); true }) {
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
pub struct Waylight { state: Arc<Mutex<State>>, beams: OnceLock<SettingKey>, death: OnceLock<SettingKey> }

#[mod_api::sunrise_mod]
impl Hooks for Waylight {
    fn register(&self, r: &mut dyn Registrar, _: &RegistrationContext) {
        r.register_key_mapping(KeyRegistration::new("panel", "key.keyboard.k")
            .label("waylight.key.panel").category("waylight.key.category").context(KeyConflictContext::InGame));
        for (slot, id, label, tooltip) in [
            (&self.beams, "beams", "waylight.settings.beams", "waylight.settings.beams.tip"),
            (&self.death, "death", "waylight.settings.death", "waylight.settings.death.tip"),
        ] {
            if let Ok(key) = r.register_setting(SettingSpec::toggle(id, label, true).tooltip(tooltip)) {
                let _ = slot.set(key);
            }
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
    fn client_tick_pre(&self, host: &mut dyn ClientHost, _: &mut ClientTickPreEvent) {
        let Some(player) = host.local_player() else {
            let mut state = lock(&self.state);
            state.last_player = None;
            state.clear.clear();
            return;
        };
        {
            let mut state = lock(&self.state);
            state.ensure(host);
            state.beams = self.beams.get().and_then(|&key| host.setting_bool(key).ok()).unwrap_or(true);
            state.death_enabled = self.death.get().and_then(|&key| host.setting_bool(key).ok()).unwrap_or(true);
            let dim = host.dimension();
            if let Some(pos) = player.entity().position(host).filter(|p| p.iter().all(|v| v.is_finite() && v.abs() < 30_000_000.0)) {
                state.last_player = Some((player.uuid(), dim.into(), pos.map(|v| v.floor() as i32)));
            }
            let eye = host.camera_entity().and_then(|entity| host.entity_eye_position(entity));
            let clear = if state.beams && !state.muted {
                if let (Some(eye), Some(level)) = (eye, host.level(dim)) {
                    core::choose(&state.marks, dim, eye, state.tracked).into_iter().filter(|c| c.near).filter_map(|c| {
                        let [x, y, z] = c.mark.anchor();
                        matches!(host.level_clip(level, eye, [x, y + 1.25, z], ClipBlock::Visual, ClipFluid::None, CollisionContext::Empty), Ok(ClipOutcome::Miss)).then_some((c.mark.id, c.mark.pos))
                    }).collect()
                } else { vec![] }
            } else { vec![] };
            state.clear = clear;
            if state.clear_dim != dim { state.clear_dim = dim.into(); }
        }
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
            marks.push(Mark { id: DEATH_ID, dimension, pos, name: "RIP".into(), color: 4, visible: true, icon: 5 });
            true
        }) { state.tracked = Some(DEATH_ID); }
    }
    fn screen_init_post(&self, _: &dyn ClientHost, ev: &mut ScreenInitPostEvent<'_>) {
        if ev.screen.mod_screen == Some(ID) {
            panel::mount(Arc::clone(&self.state), [ev.screen.rect[2], ev.screen.rect[3]], ev.widgets);
        }
    }
    fn submit_custom_geometry(&self, host: &dyn ClientHost, ev: &mut SubmitCustomGeometryEvent<'_>) {
        let state = lock(&self.state);
        if state.muted { return; }
        let camera = ev.view.camera_position();
        for chosen in core::choose(&state.marks, host.dimension(), camera, state.tracked) {
            let mark = chosen.mark;
            let anchor = mark.anchor();
            let rgb = COLORS[mark.color];
            let clear = state.clear_dim == host.dimension() && state.clear.contains(&(mark.id, mark.pos));
            if core::show_beam(chosen.near, state.beams, clear) {
                draw_beacon(ev, anchor, rgb);
            } else {
                let mut icon = Text::literal(ICONS[mark.icon].0);
                icon.style.color = Some(format!("#{rgb:06x}"));
                let alpha = if chosen.distance <= 512.0 { 235 } else { 195 };
                let scale = (chosen.distance.clamp(4.0, 48.0) * 0.0075) as f32;
                let _ = ev.draw.name_tag(core::icon_anchor(camera, anchor), &icon, NameTagOptions::new(true, false, 255).with_scale(scale).with_faded_alpha(alpha));
            }
        }
    }
}

fn run_command(state: &Mutex<State>, host: &mut dyn ClientHost, cmd: &CommandInvocation, action: &str) -> i32 {
    let Some(CommandArgumentValue::String(name)) = cmd.argument("name") else { return 0 };
    let mut state = lock(state);
    state.ensure(host);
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
    drop(state);
    let msg = if ok { words("saved", "Waypoint updated") } else { words("failed", "Not saved: check the profile, name or waypoint limit") };
    let _ = host.chat_line(msg);
    i32::from(ok)
}

fn draw_beacon(ev: &mut SubmitCustomGeometryEvent<'_>, [x, y, z]: [f64; 3], rgb: u32) {
    let mut quads = Vec::with_capacity(10);
    for (bottom, top, alpha) in [(0.10, 3.0, 120u32), (3.0, 7.0, 86), (7.0, 12.0, 55), (12.0, 18.0, 26)] {
        let w = 0.27;
        quads.push(WorldQuad::new([[x-w,y+top,z],[x-w,y+bottom,z],[x+w,y+bottom,z],[x+w,y+top,z]], alpha << 24 | rgb, WorldDepth::Tested));
        quads.push(WorldQuad::new([[x,y+top,z-w],[x,y+bottom,z-w],[x,y+bottom,z+w],[x,y+top,z+w]], alpha << 24 | rgb, WorldDepth::Tested));
    }
    let ring: [[f64; 3]; 8] = std::array::from_fn(|i| {
        let a = (i as f64) * std::f64::consts::TAU / 8.0;
        [x + 0.72 * a.cos(), y + 0.045, z + 0.72 * a.sin()]
    });
    let lines: [WorldLine; 9] = std::array::from_fn(|i| {
        if i < 8 { WorldLine::new(ring[i], ring[(i + 1) % 8], 0xc0000000 | rgb, 1.4, WorldDepth::Tested) }
        else { WorldLine::new([x,y+0.14,z],[x,y+8.0,z], 0xe8000000 | rgb, 2.6, WorldDepth::Tested) }
    });
    let _ = ev.draw.quads(&quads);
    let _ = ev.draw.lines(&lines);
}

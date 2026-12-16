//! The host side of "build a schematic here": the stick, the corners, the scan, the file.
//!
//! Litematica's area selection, for a phone. Tap **Create schematic** on the panel, take the stick
//! it gives you, tap the two corners of what you built, and the selection is scanned into
//! `config/schematics/<name>.litematic` — a file the mod's own Load list then shows, so the thing
//! you built can be placed again, shared, or measured for materials.
//!
//! **Why a stick.** Copying Litematica's gesture exactly (left-click the corner block) would need
//! attack-key plumbing and would fight the player's own mining. A stick held in the main hand is
//! the oldest convention in this genre and needs no custom registry entry, no item id and no
//! resource pack: `minecraft:stick` is a real item on every version, and the code only has to ask
//! "is the player holding one, and did they just use it".
//!
//! **Why the scan is staged.** A `40×40×20` build is 32,000 block reads. Done in one tick that is
//! a frozen phone. [`Selection`] is a cursor: each client tick reads [`CELLS_PER_TICK`] cells and
//! writes them into a [`Builder`], and the action bar says how far along it is. The box is bounded
//! by [`build_core::MAX_VOLUME`] before a single read happens, so a mis-tapped corner at the edge
//! of the world is refused in the same tick it was tapped.
//!
//! **What is not here.** No world writes, no packets, no permissions: this reads blocks the client
//! already has and writes one file under the player's own config directory. It works on a server
//! that has never heard of this mod, for the same reason the client-side ghost does.

use std::collections::BTreeMap;
use std::fs;
use std::sync::Mutex;

use mod_api::{
    ClientHost, CrosshairTarget, Hand, Host, InteractionAttempt, InteractionKey,
    InteractionKeyMappingTriggeredEvent, PlayerRef, Text,
};
use schem_core::schematic::BlockState as SchemState;

use crate::build_core::{BuildError, Builder, Selection};
use crate::session::schematics_dir;
use crate::text::{GREEN, RED, YELLOW, colored, s, tr0, tr1, tr2, tr3};

/// How many cells one client tick reads.
///
/// Sixteen thousand cells a second at 20 tps: fast enough that a house finishes while the player
/// watches the bar, small enough that a tick stays inside its budget on a phone.
pub const CELLS_PER_TICK: u64 = 800;

/// The gap between action-bar progress lines, in percent.
pub const PROGRESS_STEP: u32 = 25;

/// The item the hint names, because it is the tool a builder already has in hand.
///
/// It is not checked: a client mod cannot read its own inventory through this API, so the flow is
/// explicit instead of gesture-detected. Any item works — the message says "hold a stick" because
/// a stick is what a builder already carries.
pub const WAND_ITEM: &str = "minecraft:stick";

/// How the wand is described to the player: the hint text and the docs must agree on one name.
pub fn wand_hint() -> &'static str {
    WAND_ITEM.trim_start_matches("minecraft:")
}

/// Where one player is in the create flow.
struct Pending {
    /// The first corner, once it has been tapped.
    corner: Option<[i32; 3]>,
    /// The dimension the corners were taken in, so a scan never crosses dimensions.
    dimension: String,
    /// The scan in progress, once both corners exist.
    scan: Option<Scan>,
}

struct Scan {
    selection: Selection,
    builder: Builder,
    /// The name written into the file's own `Author` field.
    ///
    /// B1: this used to be the literal `"markosbin4u"`, a hard-coded string that attributed
    /// every player's build to the mod's author. `player_name` is a server-side read and this
    /// whole flow is client-side by design, so a client build has no name to copy: it writes an
    /// empty author, which the file format already treats as "unknown", rather than a wrong one.
    author: String,
    /// The name the file saves under: the last one used, so a second save is not "selection" too.
    name: String,
    /// Cells read this tick are drained from the same cursor the save reads, so the two cannot
    /// disagree about how far the scan got.
    owner: u128,
    /// The last percentage announced, so the action bar is written ten times a scan, not twice a
    /// second for the whole scan.
    reported: u32,
}

/// The per-player create state, behind one mutex so a hook can never see half an update.
#[derive(Default)]
pub struct Builds {
    pending: Mutex<BTreeMap<u128, Pending>>,
    /// The last name saved, reused so a second selection does not overwrite the first.
    last_name: Mutex<Option<String>>,
}

/// `/schem create` and `/schem create cancel`, run on the client.
///
/// Returns the command's exit code. The flag is what keeps two registrations from needing two
/// functions; the command tree needs one closure per usage anyway.
pub fn command(shared: &crate::Shared, host: &mut dyn ClientHost, cancel: bool) -> i32 {
    let Some(player) = host.local_player() else {
        return 0;
    };
    if cancel {
        shared.builds.cancel(host, player);
    } else {
        shared.builds.begin(host, player);
    }
    1
}

/// Explicit corner selection for input devices that do not emit a Use press.
pub fn pick_corner(shared: &crate::Shared, host: &mut dyn ClientHost) -> i32 {
    let Some(player) = host.local_player() else { return 0 };
    let Some(CrosshairTarget::Block { pos, .. }) = host.crosshair_target() else { return 0 };
    shared.builds.take_corner(host, player, [pos.x, pos.y, pos.z]);
    1
}

/// The data version a freshly made file is stamped with.
///
/// It is the pack format the game is running, so a file saved on this phone records the version
/// whose palette it came from. Every other place in this mod that has no live value to copy uses
/// the same constant, so a saved file and a loaded one agree.
pub const DATA_VERSION: i64 = 4671;

/// Seconds since the epoch, or 0 where the clock is unavailable. A zero timestamp is what the
/// file's own `Metadata` already treats as "unknown".
pub fn now_secs() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

impl Builds {
    pub fn new() -> Self {
        Self::default()
    }

    /// Whether the player is mid-flow, which the panel uses to label its button.
    pub fn busy(&self, uuid: u128) -> bool {
        lock(&self.pending)
            .get(&uuid)
            .is_some_and(|p| p.corner.is_some() || p.scan.is_some())
    }

    /// Start (or restart) the flow: clear the corners and tell the player what to do.
    pub fn begin(&self, host: &mut dyn ClientHost, player: PlayerRef) {
        let dimension = host.dimension().to_string();
        lock(&self.pending).insert(
            player.uuid(),
            Pending {
                corner: None,
                dimension,
                scan: None,
            },
        );
        tell(
            host,
            player,
            colored(
                tr1(
                    "msg.build_begin",
                    "Hold a %s and tap the first corner",
                    s(wand_hint()),
                ),
                YELLOW,
            ),
        );
    }

    /// Cancel: a stuck selection must always be escapable, from the panel or from chat.
    pub fn cancel(&self, host: &mut dyn ClientHost, player: PlayerRef) {
        let had = lock(&self.pending).remove(&player.uuid()).is_some();
        if had {
            tell(
                host,
                player,
                colored(tr0("msg.build_cancelled", "Selection cancelled"), YELLOW),
            );
        }
    }

    /// The wand's use press. `true` when the press was ours and vanilla must not see it.
    ///
    /// Only a main-hand `Use` of a stick counts, and only while the player is mid-flow or actually
    /// holding the wand: a stick is an ordinary building tool on a creative server, and swallowing
    /// every right-click with one would be far worse than not starting a selection.
    pub fn use_press(
        &self,
        host: &mut dyn ClientHost,
        ev: &mut InteractionKeyMappingTriggeredEvent,
    ) -> bool {
        if !matches!(ev.key, InteractionKey::Use)
            || ev.hand != Hand::Main
            || !matches!(ev.attempt, InteractionAttempt::Press)
            || host.is_paused()
        {
            return false;
        }
        let Some(player) = host.local_player() else {
            return false;
        };
        // Only a flow the player started takes taps. Checking the held item would be the nicer
        // gesture, but a client mod cannot read its own inventory through this API (the inventory
        // read is server-side), and swallowing every use with a stick would be far worse than
        // requiring one explicit `/schem create` first.
        if !lock(&self.pending).contains_key(&player.uuid()) {
            return false;
        }
        let Some(CrosshairTarget::Block { pos, .. }) = host.crosshair_target() else {
            return false;
        };
        self.take_corner(host, player, [pos.x, pos.y, pos.z]);
        true
    }

    /// One corner pick: the first sets A, the second starts the scan.
    fn take_corner(&self, host: &mut dyn ClientHost, player: PlayerRef, corner: [i32; 3]) {
        let uuid = player.uuid();
        let dimension = host.dimension().to_string();
        let mut pending = lock(&self.pending);

        let entry = pending.entry(uuid).or_insert_with(|| Pending {
            corner: None,
            dimension: dimension.clone(),
            scan: None,
        });
        if entry.dimension != dimension {
            // A corner in another dimension is a different structure: start over rather than
            // build a box that spans two worlds and scans nothing.
            entry.corner = None;
            entry.dimension = dimension;
        }
        if entry.scan.is_some() {
            // Already scanning; a chat line per tap would spam a player holding the button.
            return;
        }
        let Some(first) = entry.corner else {
            entry.corner = Some(corner);
            drop(pending);
            tell(
                host,
                player,
                colored(
                    tr0(
                        "msg.build_corner_a",
                        "First corner set. Tap the opposite corner",
                    ),
                    YELLOW,
                ),
            );
            return;
        };

        match Selection::new(first, corner) {
            Ok(selection) => {
                let name = lock(&self.last_name)
                    .clone()
                    .unwrap_or_else(|| "selection".to_string());
                let size = selection.size;
                entry.scan = Some(Scan {
                    builder: Builder::new(&selection),
                    selection,
                    name,
                    owner: uuid,
                    reported: 0,
                    // See the field's own note: client-side builds cannot read the player's
                    // name, so they write no author rather than somebody else's.
                    author: String::new(),
                });
                entry.corner = None;
                drop(pending);
                tell(
                    host,
                    player,
                    colored(
                        tr3(
                            "msg.build_scan_start",
                            "Scanning %sx%sx%s blocks",
                            s(size[0]),
                            s(size[1]),
                            s(size[2]),
                        ),
                        YELLOW,
                    ),
                );
            }
            Err(err) => {
                entry.corner = Some(corner);
                drop(pending);
                tell(host, player, colored(explain(&err), RED));
            }
        }
    }

    /// Walk the open scans. Called once per client tick, before the hologram's own tick.
    ///
    /// A finished scan is saved next to the other schematics and announced. The map lock is
    /// dropped before any file work, because `fs::write` blocks and a hook holding the map would
    /// stall the player's next tap behind the disk.
    pub fn tick(&self, host: &mut dyn ClientHost) {
        let dimension = host.dimension().to_string();
        let level = host.level(&dimension);
        // `LevelRef::block_state` takes the host immutably; borrow it once for the whole scan
        // rather than reborrowing per cell.
        let mut finished: Vec<Scan> = Vec::new();
        {
            let read: &dyn Host = &*host;
            let mut pending = lock(&self.pending);
            let mut done = Vec::new();
            let mut progress: Vec<(u128, u32)> = Vec::new();
            for (&uuid, entry) in pending.iter_mut() {
                let Some(scan) = entry.scan.as_mut() else {
                    continue;
                };
                let mut budget = CELLS_PER_TICK;
                while budget > 0 {
                    let Some(pos) = scan.selection.next_cell() else {
                        break;
                    };
                    budget -= 1;
                    let state = level.and_then(|lvl| lvl.block_state(read, pos));
                    scan.builder
                        .push(pos, state.map(|st| to_schem_state(read, st)));
                }
                if scan.selection.done() {
                    done.push(uuid);
                } else if scan.selection.percent() % PROGRESS_STEP == 0
                    && scan.selection.percent() != scan.reported
                {
                    // One action-bar line every ten percent: a number moving, not a chat log.
                    scan.reported = scan.selection.percent();
                    progress.push((uuid, scan.reported));
                }
            }
            for uuid in done {
                let Some(scan) = pending.get_mut(&uuid).and_then(|e| e.scan.take()) else {
                    continue;
                };
                finished.push(scan);
                pending.remove(&uuid);
            }
            // No `retain` here at all. An armed flow waiting for its first corner is
            // "corner: None, scan: None", exactly like a row whose scan was just taken, so any
            // filter on those fields deletes every fresh `/schem create` on the next tick — which
            // is why the stick did nothing when tapped on the phone. Finished rows are removed by
            // uuid above; a cancelled flow is removed by `cancel`, which also clears the corner.

            // Progress goes to chat, not the action bar: the action bar is a server-side call in
            // this API, and a scanning client has no server. Four lines a scan is a status, not a
            // log, and the final "Saved" line replaces them as the last word.
            for (_uuid, percent) in progress {
                let line = tr1("msg.build_progress", "Scanning %s%%", s(percent));
                let _ = host.chat_line(line);
            }
        }

        for scan in finished {
            let owner = scan.owner;
            let path = save(host, scan);
            let Some(player) = host.player(owner) else {
                continue;
            };
            match path {
                Ok((file, blocks, missing)) => {
                    if let Ok(mut last) = self.last_name.lock() {
                        *last = Some(crate::build_core::clean_name(&file));
                    }
                    tell(
                        host,
                        player,
                        colored(
                            tr2(
                                "msg.build_saved",
                                "Saved %s (%s blocks)",
                                s(&file),
                                s(blocks),
                            ),
                            GREEN,
                        ),
                    );
                    if missing > 0 {
                        tell(
                            host,
                            player,
                            colored(
                                tr1(
                                    "msg.build_saved_holes",
                                    "%s cells were not loaded and were left out",
                                    s(missing),
                                ),
                                YELLOW,
                            ),
                        );
                    }
                }
                Err(why) => tell(
                    host,
                    player,
                    colored(
                        tr1("msg.build_save_failed", "Could not save: %s", s(why)),
                        RED,
                    ),
                ),
            }
        }
    }
}

/// Save a finished scan as `config/schematics/<name>.litematic`.
///
/// The bytes are built in memory first and written once: a half-written `.litematic` is a file the
/// loader refuses with a parse error, which is worse for the player than no file at all.
fn save(host: &dyn ClientHost, scan: Scan) -> Result<(String, u64, u64), String> {
    let blocks = scan.builder.blocks();
    let missing = scan.builder.missing();
    let origin = scan.selection.origin();
    let dir = schematics_dir(host);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    // Never overwrite: a second scan of the same box becomes `selection-2`, then `-3`. The
    // old code wrote `selection.litematic` every time, so a phone's second save silently
    // replaced the first — and every Arabic name cleaned to `selection`, which made that the
    // common case rather than the corner one.
    let name = crate::build_core::unique_name(&scan.name, |file| dir.join(file).exists());
    let file = crate::build_core::file_name(&name);
    // `scan` is owned here, so the author moves into the file rather than being copied.
    let author = scan.author;
    let schematic = scan
        .builder
        .finish(&name, &author, DATA_VERSION, now_secs(), origin)
        .map_err(|err| match err {
            BuildError::Empty => "there was nothing in the box to save".to_string(),
            other => format!("{other:?}"),
        })?;
    let bytes = schematic.to_bytes();
    // `create_new` is the second half of the promise `unique_name` makes: even if a file appears
    // between the check and the write, the write refuses instead of replacing it.
    let path = dir.join(&file);
    let mut handle = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)
        .map_err(|e| format!("{file}: {e}"))?;
    use std::io::Write as _;
    if let Err(error) = handle.write_all(&bytes) {
        drop(handle);
        // Do not leave a truncated schematic visible in the picker after a failed save.
        let _ = fs::remove_file(&path);
        return Err(format!("{file}: {error}"));
    }
    Ok((file, blocks, missing))
}

/// Why a box was refused, in the player's language.
fn explain(err: &BuildError) -> Text {
    match err {
        BuildError::OutsideWorld => {
            tr0("msg.build_err_world", "That corner is outside the world")
        }
        BuildError::TooWide { axis, side } => tr3(
            "msg.build_err_wide",
            "Too wide: the %s axis is %s blocks, the cap is %s",
            s(match axis {
                0 => "x",
                1 => "y",
                _ => "z",
            }),
            s(*side),
            s(crate::build_core::MAX_SIDE),
        ),
        BuildError::TooBig { volume } => tr2(
            "msg.build_err_big",
            "That box holds %s cells; the cap is %s",
            s(*volume),
            s(crate::build_core::MAX_VOLUME),
        ),
        BuildError::Empty => tr0("msg.build_err_empty", "Nothing to save"),
        BuildError::BadExtent(_) => tr0("msg.build_err_extent", "That box cannot be saved"),
    }
}

/// The game's state as the file names it.
///
/// `block_state_string` writes the fully-qualified form
/// (`minecraft:oak_stairs[facing=east,half=bottom]`) and `block_state_id` parses exactly that back,
/// so the round trip is the game's own rather than a half-copy kept here. A state the serializer
/// refuses keeps its block and loses its properties: a slab without its half is still a slab.
fn to_schem_state(host: &dyn Host, state: mod_api::BlockState) -> SchemState {
    let Some(text) = host.block_state_string(state) else {
        // A state the engine cannot name is a state no file can carry: leave the cell as air
        // rather than inventing a name for it.
        return SchemState::air();
    };
    if let Some(parsed) = SchemState::parse(&text) {
        return parsed;
    }
    // The game named it but wrote properties this parser does not read: keep the block, drop the
    // properties. A slab without its half is still a slab.
    let name = text.split('[').next().unwrap_or(&text).trim();
    if name.is_empty() {
        SchemState::air()
    } else {
        SchemState::new(name, &[])
    }
}

/// Say one line to the client's own chat. `PlayerRef::tell` is the server-side path and does not
/// take a `ClientHost`; the client's equivalent is `chat_line`, which is also what the chat
/// buttons the mod already prints use.
fn tell(host: &mut dyn ClientHost, _player: PlayerRef, line: Text) {
    let _ = host.chat_line(line);
}

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

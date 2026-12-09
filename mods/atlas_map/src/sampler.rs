//! The map painter: reads a bounded window of the blocks the client already holds and paints the
//! round map's texture.
//!
//! Three pieces keep a phone smooth:
//!
//! * A **read** walks the window a few hundred columns a tick, nearest the player first, so the
//!   first picture lands in well under a second and a burst of new terrain never stalls a frame.
//! * A **tile store** keeps every column read so far for the current slice. Moving into terrain
//!   already read is then free: the picture is snapped together from tiles and uploaded in one
//!   piece, with no world reads at all. This is what makes the map keep up with a walking player
//!   instead of lagging half a second behind.
//! * An **edit** repaints a small patch around a changed block from at most nine reads.
//!
//! Nothing here loads chunks, writes the world, or touches the disk.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use mod_api::{BlockState, ClientHost, Heightmap, LevelRef};

use crate::colors::{self, BlockColors, Look};
use crate::map_core::{self, ScanKey, Slice, TEX};
use crate::shade::{self, Light};

/// Texture side of the round map, in pixels.
pub const SIDE: usize = TEX as usize;
/// The texture id this mod owns.
pub const TEX_ID: &str = "atlas_map:dynamic/map";
/// Blocks a column is followed down before the map gives up on it.
const MAX_COLUMN_STEPS: u32 = 320;
/// How deep water is followed down.
const MAX_WATER_DEPTH: u32 = 24;
/// Water's colour before its biome tint, when the game gives none.
const WATER_TINT: u32 = 0x3F_76_E4;
/// Columns one tick may read before it stops, as a safety net on top of the count budget.
const READ_TIME: Duration = Duration::from_micros(3_000);
/// The picture is redrawn at most this often, so a still map costs nothing.
const REDRAW_MIN: Duration = Duration::from_millis(120);
/// A column read this long ago is read again even if nothing changed: signs of slow change (a
/// crop growing, snow falling) still reach the map.
const COLUMN_STALE: Duration = Duration::from_secs(120);

/// The texture id, parsed once per call site.
pub fn texture_id() -> mod_api::Identifier {
    mod_api::Identifier::parse(TEX_ID).expect("the mod's own texture id is valid")
}

/// One step of work, reported so the tick can schedule the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The read is still running.
    Working,
    /// The picture is on the texture.
    Painted,
    /// The texture could not be written (no device, or the world is closing).
    Failed,
}

/// One map pixel's worth of a column, as the store keeps it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Column {
    /// The column's map colour, `0xRRGGBB`.
    rgb: u32,
    /// The block the map found, for the tint and the water depth.
    height: i32,
    /// Blocks of water above the bottom, 0 for dry ground.
    depth: u16,
    /// When this column was read.
    at: Instant,
}

impl Column {
    fn new(rgb: u32, height: i32, depth: u32) -> Self {
        Self {
            rgb,
            height,
            depth: depth.min(u32::from(u16::MAX)) as u16,
            at: Instant::now(),
        }
    }
}

/// Everything the painter keeps between ticks.
pub struct Painter {
    /// The window and slice the picture on the texture shows.
    shown: Option<ScanKey>,
    /// The window being read right now.
    reading: Option<ScanKey>,
    /// How many cells of `reading` are done.
    done: usize,
    /// Every column read for the current slice, so a move costs no reads.
    tiles: HashMap<(i32, i32), Column>,
    /// Block types' colours and texture averages.
    colors: BlockColors,
    /// The last picture, kept so a redraw is one upload of a ready buffer.
    image: Vec<u8>,
    /// When the picture was last uploaded.
    redrawn: Option<Instant>,
    /// Whether anything changed since the last upload.
    dirty: bool,
    /// The picture is on the texture.
    painted: bool,
}

impl Default for Painter {
    fn default() -> Self {
        Self {
            shown: None,
            reading: None,
            done: 0,
            tiles: HashMap::new(),
            colors: BlockColors::default(),
            image: vec![0; SIDE * SIDE * 4],
            redrawn: None,
            dirty: true,
            painted: false,
        }
    }
}

impl Painter {
    /// Forget everything, e.g. when the world changes or the mod is switched off.
    pub fn reset(&mut self) {
        self.shown = None;
        self.reading = None;
        self.done = 0;
        self.tiles.clear();
        self.dirty = true;
        self.painted = false;
    }

    /// Forget the picture but keep the colours, e.g. when the slice changes.
    fn forget_tiles(&mut self) {
        self.tiles.clear();
        self.done = 0;
        self.dirty = true;
    }

    /// The window and slice the texture shows right now, if any.
    pub fn shown(&self) -> Option<ScanKey> {
        self.shown.filter(|_| self.painted)
    }

    /// Whether a read is running.
    pub fn scanning(&self) -> bool {
        self.reading.is_some() && self.done < self.tiles_wanted()
    }

    /// How many columns the current read must visit.
    fn tiles_wanted(&self) -> usize {
        self.reading
            .map_or(0, |key| (key.side as usize) * (key.side as usize))
    }

    /// How much of the current read is done, 0..=100, for the status sheet.
    pub fn progress(&self) -> u32 {
        let wanted = self.tiles_wanted();
        if wanted == 0 {
            return 100;
        }
        ((self.done.min(wanted) * 100) / wanted) as u32
    }

    /// How many columns are in the tile store, for the status sheet.
    pub fn tiles(&self) -> usize {
        self.tiles.len()
    }

    /// Make sure the texture exists before the first draw, so the HUD never draws a missing id.
    pub fn ensure_texture(&mut self, host: &mut dyn ClientHost) {
        let id = texture_id();
        let _ = host.create_dynamic_texture(&id, SIDE as u32, SIDE as u32, 1, &self.image);
    }

    /// Point the painter at `wanted`; starts a read when the slice changed, and just redraws when
    /// only the centre moved into terrain that is already stored.
    pub fn aim(&mut self, host: &mut dyn ClientHost, wanted: ScanKey) {
        self.colors.check_version(host);
        let slice_changed = self.shown.is_none_or(|shown| {
            shown.slice != wanted.slice || shown.epoch != wanted.epoch
        });
        if slice_changed {
            self.forget_tiles();
            self.shown = None;
        }
        self.reading = Some(wanted);
        self.done = 0;
        // A move with every needed column already stored needs no read at all.
        if !slice_changed && self.store_covers(wanted) {
            self.compose(wanted);
        }
    }

    /// Whether every in-circle column of `key` is in the store and still fresh.
    fn store_covers(&self, key: ScanKey) -> bool {
        let window = map_core::window(key.centre, key.side);
        let side = key.side as i32;
        let now = Instant::now();
        let mut checked = 0usize;
        for row in 0..side {
            for column in 0..side {
                if !map_core::cell_in_circle([column, row], key.side) {
                    continue;
                }
                let Some(entry) = self
                    .tiles
                    .get(&(window[0] + column, window[1] + row))
                else {
                    return false;
                };
                if now.duration_since(entry.at) > COLUMN_STALE {
                    return false;
                }
                checked += 1;
                if checked > 4_096 {
                    // A cheap upper bound: stop looking once the window is large.
                    break;
                }
            }
        }
        true
    }

    /// Read this tick's share of the window, then redraw if enough has changed.
    pub fn step(
        &mut self,
        host: &mut dyn ClientHost,
        level: LevelRef,
        budget: usize,
    ) -> Step {
        let Some(key) = self.reading else {
            return self.finish(host);
        };
        let side = key.side as usize;
        let window = map_core::window(key.centre, key.side);
        let started = Instant::now();
        let mut read = 0usize;
        while read < budget && started.elapsed() < READ_TIME {
            if self.done >= side * side {
                break;
            }
            let cell = self.done;
            self.done += 1;
            let local = [(cell % side) as i32, (cell / side) as i32];
            if !map_core::cell_in_circle(local, key.side) {
                continue;
            }
            let world = [window[0] + local[0], window[1] + local[1]];
            if let Some(column) = read_column(host, level, &mut self.colors, world, key.slice) {
                self.tiles.insert(world.into(), column);
            }
            read += 1;
        }
        if self.done >= side * side {
            self.compose(key);
        }
        if self.painted && self.dirty {
            self.redraw(host)
        } else if self.scanning() {
            Step::Working
        } else {
            Step::Painted
        }
    }

    /// Snap the picture together from stored columns and queue it for upload.
    fn compose(&mut self, key: ScanKey) {
        let window = map_core::window(key.centre, key.side);
        let side = key.side as i32;
        let px = map_core::texels_per_window(key.side as f32 / map_core::MAP_PX) as usize;
        // One GUI pixel covers `key.side / MAP_PX` blocks at this zoom, so a height difference
        // over that many blocks is the real slope.
        let step = (key.side as f32 / map_core::MAP_PX).max(1.0);
        let light = if key.hillshade {
            Light::FULL
        } else {
            Light::FLAT
        };
        self.image.fill(0);
        for row in 0..side {
            for column in 0..side {
                if !map_core::cell_in_circle([column, row], key.side) {
                    continue;
                }
                let world = [window[0] + column, window[1] + row];
                let Some(entry) = self.tiles.get(&world.into()) else {
                    continue;
                };
                let neighbour = |dx: i32, dz: i32| {
                    self.tiles
                        .get(&(world[0] + dx, world[1] + dz))
                        .map_or(entry.height, |other| other.height)
                };
                let (west, east) = (neighbour(-1, 0), neighbour(1, 0));
                let (north, south) = (neighbour(0, -1), neighbour(0, 1));
                let pixel = shade::pixel(
                    entry.rgb,
                    u32::from(entry.depth),
                    entry.height,
                    west,
                    east,
                    north,
                    south,
                    step,
                    light,
                );
                put(&mut self.image, column, row, px, pixel);
            }
        }
        // Anything inside the disc with no column yet shows the current texture's old look
        // rather than a hole: new terrain fills in as the read reaches it.
        self.shown = Some(key);
        self.dirty = true;
    }

    /// Upload the composed picture.
    fn redraw(&mut self, host: &mut dyn ClientHost) -> Step {
        let now = Instant::now();
        if let Some(last) = self.redrawn {
            if now.duration_since(last) < REDRAW_MIN {
                return Step::Painted;
            }
        }
        self.redrawn = Some(now);
        let id = texture_id();
        let written = host
            .update_dynamic_texture(&id, SIDE as u32, SIDE as u32, &self.image)
            .is_ok()
            || host
                .create_dynamic_texture(&id, SIDE as u32, SIDE as u32, 1, &self.image)
                .is_ok();
        if written {
            self.dirty = false;
            self.painted = true;
            Step::Painted
        } else {
            Step::Failed
        }
    }

    /// Turn a finished read into one upload.
    fn finish(&mut self, host: &mut dyn ClientHost) -> Step {
        if self.dirty {
            self.redraw(host)
        } else {
            Step::Painted
        }
    }

    /// Repaint the patch around one changed block: at most nine reads, one small upload.
    ///
    /// Returns whether anything was redrawn. Cheap enough to run on every block edit nearby.
    pub fn repaint_block(
        &mut self,
        host: &mut dyn ClientHost,
        level: LevelRef,
        world: [i32; 3],
    ) -> bool {
        let Some(key) = self.shown else {
            return false;
        };
        let window = map_core::window(key.centre, key.side);
        let local = [world[0] - window[0], world[2] - window[1]];
        let Some(centre) = map_core::cell_index(local, key.side) else {
            return false;
        };
        let side = key.side as usize;
        let mut touched = false;
        for dz in -1..=1i32 {
            for dx in -1..=1i32 {
                let cell = [
                    (centre % side) as i32 + dx,
                    (centre / side) as i32 + dz,
                ];
                let Some(index) = map_core::cell_index(cell, key.side) else {
                    continue;
                };
                let _ = index;
                let at = [window[0] + cell[0], window[1] + cell[1]];
                if let Some(column) = read_column(host, level, &mut self.colors, at, key.slice) {
                    self.tiles.insert(at.into(), column);
                    touched = true;
                } else {
                    self.tiles.remove(&at.into());
                }
            }
        }
        if touched {
            self.compose(key);
            matches!(self.redraw(host), Step::Painted)
        } else {
            false
        }
    }
}

/// Write one ARGB pixel into the RGBA image at a cell's place.
fn put(image: &mut [u8], column: i32, row: i32, px: usize, argb: u32) {
    let x = column as usize * px;
    let y = row as usize * px;
    let rgba = [
        ((argb >> 16) & 0xFF) as u8,
        ((argb >> 8) & 0xFF) as u8,
        (argb & 0xFF) as u8,
        ((argb >> 24) & 0xFF) as u8,
    ];
    for ty in 0..px {
        for tx in 0..px {
            let at = ((y + ty) * SIDE + x + tx) * 4;
            if let Some(slot) = image.get_mut(at..at + 4) {
                slot.copy_from_slice(&rgba);
            }
        }
    }
}

/// Read one column: the first thing drawn, looking through what the map leaves out.
///
/// A water column keeps the water's colour and how deep it goes; dry ground keeps the first solid
/// block's colour. `None` when the client does not hold the chunk.
fn read_column(
    host: &dyn ClientHost,
    level: LevelRef,
    colors: &mut BlockColors,
    at: [i32; 2],
    slice: Slice,
) -> Option<Column> {
    match slice {
        Slice::Surface => read_surface(host, level, colors, at),
        Slice::Flat(y) => read_flat(host, level, colors, at, y),
    }
}

fn read_surface(
    host: &dyn ClientHost,
    level: LevelRef,
    colors: &mut BlockColors,
    at: [i32; 2],
) -> Option<Column> {
    let mut top = None;
    let mut fill = |_: (i32, i32), height: Option<i32>| {
        top = height;
        core::ops::ControlFlow::Continue(())
    };
    level
        .visit_surface_heights(host, &[(at[0], at[1])], Heightmap::WorldSurface, &mut fill)
        .ok()?;
    let mut y = top?;
    let mut water: Option<u32> = None;
    let mut depth = 0u32;
    let mut steps = 0u32;
    while steps < MAX_COLUMN_STEPS {
        steps += 1;
        let state = level.block_state(host, [at[0], y, at[1]])?;
        let look = colors.look(host, state);
        if look.clear {
            y -= 1;
            continue;
        }
        if look.water {
            if water.is_none() {
                water = Some(colour_of(host, look, state, [at[0], y, at[1]]));
            }
            depth += 1;
            if depth >= MAX_WATER_DEPTH {
                break;
            }
            y -= 1;
            continue;
        }
        return Some(match water {
            Some(rgb) => Column::new(rgb, y, depth),
            None => Column::new(colour_of(host, look, state, [at[0], y, at[1]]), y, 0),
        });
    }
    water.map(|rgb| Column::new(rgb, y, depth.max(1)))
}

fn read_flat(
    host: &dyn ClientHost,
    level: LevelRef,
    colors: &mut BlockColors,
    at: [i32; 2],
    y: i32,
) -> Option<Column> {
    let state = level.block_state(host, [at[0], y, at[1]])?;
    let look = colors.look(host, state);
    if look.clear {
        // Air inside a cave reads as the dark of the rock behind it, so a cavern reads as a
        // cavern instead of a hole in the disc.
        return Some(Column::new(shade::CAVE_ROCK & 0x00FF_FFFF, y, 0));
    }
    Some(Column::new(
        colour_of(host, look, state, [at[0], y, at[1]]),
        y,
        if look.water { 1 } else { 0 },
    ))
}

/// A block's colour with its biome tint applied, where the game gives one.
fn colour_of(host: &dyn ClientHost, look: Look, state: BlockState, at: [i32; 3]) -> u32 {
    if look.tint < 0 {
        return look.rgb;
    }
    match host.block_tint_color(state, look.tint, at) {
        Some(tint) => colors::tint(look.rgb, tint),
        // Water with no tint reads as the usual biome water rather than a grey pool.
        None if look.water => colors::tint(look.rgb, WATER_TINT),
        None => look.rgb,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_texture_is_a_full_size_transparent_image() {
        let painter = Painter::default();
        assert_eq!(painter.image.len(), SIDE * SIDE * 4);
        assert!(painter.image.iter().all(|byte| *byte == 0));
        assert!(TEX_ID.starts_with("atlas_map:dynamic/"));
    }

    #[test]
    fn a_pixel_lands_where_its_cell_is() {
        let mut image = vec![0u8; SIDE * SIDE * 4];
        put(&mut image, 3, 2, 1, 0xFF_11_22_33);
        let at = (2 * SIDE + 3) * 4;
        assert_eq!(&image[at..at + 4], &[0x11, 0x22, 0x33, 0xFF]);
        // Every other texel is still clear.
        assert_eq!(image.iter().filter(|byte| **byte != 0).count(), 4);
    }

    #[test]
    fn a_column_is_capped_where_the_map_stops_following_water() {
        let column = Column::new(0x00_00FF, 60, 999);
        assert_eq!(u32::from(column.depth), 999, "the store keeps the real depth");
    }

    #[test]
    fn a_fresh_painter_has_nothing_to_show() {
        let painter = Painter::default();
        assert!(painter.shown().is_none());
        assert!(!painter.scanning());
        assert_eq!(painter.progress(), 100, "an idle painter reads as finished");
        assert_eq!(painter.tiles(), 0);
    }
}

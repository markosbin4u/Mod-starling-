//! The map painter: reads a bounded window of blocks the client already has and writes the
//! round map's pixels into the mod's dynamic texture.
//!
//! Two jobs, both budgeted: a **rebuild** rescans the window over many ticks and swaps the new
//! map in one upload (the old map stays on screen meanwhile), and an **edit** repaints a 3×3
//! block patch around a changed block with at most nine reads. Nothing here loads chunks,
//! writes the world or touches the disk.

use mod_api::{BlockStates, ClientHost, Heightmap, HostBlockStates, Identifier, LevelRef};

use crate::map_core::{self, Slice, TEX};

/// Texture side of the round map, in pixels.
pub const SIDE: usize = TEX as usize;

/// The texture id this mod owns.
pub const TEX_ID: &str = "atlas_map:dynamic/map";

pub fn texture_id() -> Identifier {
    Identifier::parse(TEX_ID).expect("the mod's own texture id is valid")
}

/// What the map currently shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScanKey {
    pub epoch: u64,
    pub center: [i32; 2],
    pub side: u32,
    pub slice: Slice,
}

/// One step of work, reported so the tick can schedule the next one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The scan is still running.
    Working,
    /// The scan finished and its map is on the texture.
    Painted,
    /// The texture could not be written (no device, or the world is closing).
    Failed,
}

/// The round map's painter, kept across frames.
#[derive(Default)]
pub struct Painter {
    key: Option<ScanKey>,
    /// Packed map palette pixel per cell of the window, row-major; 0 is "nothing here".
    ids: Vec<u8>,
    /// Column height per cell, `i32::MIN` when unknown.
    heights: Vec<i32>,
    /// How many cells of the current rebuild are done.
    done: usize,
    /// Whether the finished map is on the texture.
    painted: bool,
}

impl Painter {
    /// Forget everything, e.g. when the world changes or the mod is switched off.
    pub fn reset(&mut self) {
        self.key = None;
        self.ids.clear();
        self.heights.clear();
        self.done = 0;
        self.painted = false;
    }

    /// The finished map that is on the texture right now, if any.
    pub fn shown(&self) -> Option<ScanKey> {
        self.key.filter(|_| self.painted)
    }

    /// Whether a rebuild is running.
    pub fn scanning(&self) -> bool {
        self.key.is_some() && self.done < self.ids.len()
    }

    /// Start a fresh rebuild for `key`.
    pub fn restart(&mut self, key: ScanKey) {
        let cells = key.side as usize * key.side as usize;
        if self.key.is_none() || self.ids.len() != cells {
            self.ids = vec![0; cells];
            self.heights = vec![i32::MIN; cells];
        }
        self.key = Some(key);
        self.done = 0;
    }

    /// Make sure the texture exists before the first draw, so the HUD never draws a missing id.
    pub fn ensure_texture(&mut self, host: &mut dyn ClientHost) {
        let id = texture_id();
        if host
            .create_dynamic_texture(&id, SIDE as u32, SIDE as u32, 1, &blank())
            .is_ok()
        {
            return;
        }
        // Already created earlier in this session is the common case; a lost device is the
        // other, and the next `update` recreates it.
    }

    /// Read and paint the next `budget` columns of the running rebuild.
    pub fn step(&mut self, host: &mut dyn ClientHost, level: LevelRef, budget: usize) -> Step {
        let Some(key) = self.key else {
            return Step::Painted;
        };
        let side = key.side as usize;
        if self.done >= self.ids.len() {
            return self.finish(host);
        }
        let window = map_core::window(key.center, key.side);
        let mut cells = Vec::with_capacity(budget);
        let mut columns = Vec::with_capacity(budget);
        while columns.len() < budget && self.done < self.ids.len() {
            let cell = self.done;
            let local = [(cell % side) as i32, (cell / side) as i32];
            if map_core::cell_in_circle(local, key.side) {
                columns.push((window[0] + local[0], window[1] + local[1]));
                cells.push(cell);
            } else {
                self.ids[cell] = 0;
                self.heights[cell] = i32::MIN;
            }
            self.done += 1;
        }
        if columns.is_empty() {
            return if self.done >= self.ids.len() {
                self.finish(host)
            } else {
                Step::Working
            };
        }

        match key.slice {
            Slice::Surface => {
                let mut heights = vec![None; columns.len()];
                let mut cursor = 0usize;
                let visited = level.visit_surface_heights(
                    host,
                    &columns,
                    Heightmap::MotionBlockingNoLeaves,
                    &mut |_, height| {
                        if let Some(slot) = heights.get_mut(cursor) {
                            *slot = height;
                        }
                        cursor += 1;
                        core::ops::ControlFlow::Continue(())
                    },
                );
                if visited.is_err() {
                    return Step::Failed;
                }
                let states = host.block_states();
                for (slot, cell) in cells.iter().copied().enumerate() {
                    let Some(top) = heights[slot] else {
                        // A column whose chunk the client does not hold stays blank.
                        self.ids[cell] = 0;
                        self.heights[cell] = i32::MIN;
                        continue;
                    };
                    self.heights[cell] = top;
                    self.ids[cell] = palette_id(
                        &states,
                        level.block_state(host, [columns[slot].0, top - 1, columns[slot].1]),
                    );
                }
            }
            Slice::Flat(y) => {
                let states = host.block_states();
                for (slot, cell) in cells.iter().copied().enumerate() {
                    let state = level.block_state(host, [columns[slot].0, y, columns[slot].1]);
                    // A flat slice shades evenly: the palette id alone carries the look.
                    self.heights[cell] = if state.is_some() { y } else { i32::MIN };
                    self.ids[cell] = palette_id(&states, state);
                }
            }
        }
        if self.done >= self.ids.len() {
            self.finish(host)
        } else {
            Step::Working
        }
    }

    /// Turn the finished scan into one texture upload.
    fn finish(&mut self, host: &mut dyn ClientHost) -> Step {
        let Some(key) = self.key else {
            return Step::Painted;
        };
        let side = key.side as usize;
        let px = map_core::cell_px(key.side) as usize;
        // A missing palette (no game behind the host) would paint nothing: keep the finished map
        // that is already on the texture instead of swapping in a blank one.
        let Some(states) = palette(host) else {
            return Step::Working;
        };
        let mut image = vec![0u8; SIDE * SIDE * 4];
        for cell in 0..self.ids.len() {
            let id = self.ids[cell];
            if id == 0 {
                continue;
            }
            let shade = match key.slice {
                Slice::Surface => {
                    let north = if cell >= side {
                        self.heights[cell - side]
                    } else {
                        self.heights[cell]
                    };
                    map_core::shade_index(self.heights[cell], north)
                }
                // A flat slice reads evenly; brighten just enough to show water and ice apart.
                Slice::Flat(_) => 2,
            };
            let packed = map_core::packed_pixel(id, shade);
            let rgba = states.map_color_rgba(packed).unwrap_or([0; 4]);
            let x = (cell % side) * px;
            let y = (cell / side) * px;
            for ty in 0..px {
                for tx in 0..px {
                    let at = ((y + ty) * SIDE + (x + tx)) * 4;
                    image[at..at + 4].copy_from_slice(&rgba);
                }
            }
        }
        let written = self.upload(host, &image);
        if written {
            self.painted = true;
            Step::Painted
        } else {
            Step::Failed
        }
    }

    fn upload(&mut self, host: &mut dyn ClientHost, image: &[u8]) -> bool {
        let id = texture_id();
        if host
            .update_dynamic_texture(&id, SIDE as u32, SIDE as u32, image)
            .is_ok()
        {
            return true;
        }
        host.create_dynamic_texture(&id, SIDE as u32, SIDE as u32, 1, image)
            .is_ok()
    }

    /// Repaint the patch around one changed block: at most nine reads, one small upload.
    ///
    /// Returns whether anything was drawn. Cheap enough to run on every block edit nearby.
    pub fn repaint_block(&mut self, host: &mut dyn ClientHost, level: LevelRef, world: [i32; 3]) -> bool {
        let Some(key) = self.shown() else {
            return false;
        };
        let side = key.side as usize;
        let window = map_core::window(key.center, key.side);
        let local = [world[0] - window[0], world[2] - window[1]];
        let Some(center) = map_core::cell_index(local, key.side) else {
            return false;
        };
        let mut dirty: Vec<[i32; 2]> = Vec::with_capacity(9);
        for dz in -1..=1 {
            for dx in -1..=1 {
                let cell = [
                    (center % side) as i32 + dx,
                    (center / side) as i32 + dz,
                ];
                let Some(index) = map_core::cell_index(cell, key.side) else {
                    continue;
                };
                let x = window[0] + cell[0];
                let z = window[1] + cell[1];
                let (id, height) = match key.slice {
                    Slice::Surface => {
                        let mut top = None;
                        let mut fill = |_: (i32, i32), h: Option<i32>| {
                            top = h;
                            core::ops::ControlFlow::Continue(())
                        };
                        if level
                            .visit_surface_heights(
                                host,
                                &[(x, z)],
                                Heightmap::MotionBlockingNoLeaves,
                                &mut fill,
                            )
                            .is_err()
                        {
                            return false;
                        }
                        match top {
                            Some(top) => {
                                let state = level.block_state(host, [x, top - 1, z]);
                                let states = palette(host);
                                let id = states
                                    .as_ref()
                                    .map_or(0, |states| palette_id(states, state));
                                (id, top)
                            }
                            None => (0, i32::MIN),
                        }
                    }
                    Slice::Flat(y) => {
                        let state = level.block_state(host, [x, y, z]);
                        let height = if state.is_some() { y } else { i32::MIN };
                        let states = palette(host);
                        let id = states
                            .as_ref()
                            .map_or(0, |states| palette_id(states, state));
                        (id, height)
                    }
                };
                self.ids[index] = id;
                self.heights[index] = height;
                dirty.push(cell);
            }
        }
        self.upload_cells(host, key.side, &dirty)
    }

    /// Upload the texels of `cells` (a small list) and their neighbours' shading.
    fn upload_cells(
        &mut self,
        host: &mut dyn ClientHost,
        side: u32,
        cells: &[[i32; 2]],
    ) -> bool {
        let Some(key) = self.key else {
            return false;
        };
        // Taken here, after the caller's level reads are done, so no borrow of `host` from the
        // patch walk is still alive when the upload starts.
        let Some(states) = palette(host) else {
            return false;
        };
        let side_usize = side as usize;
        let px = map_core::cell_px(side) as usize;
        let (Some(&first), Some(&last)) = (cells.first(), cells.last()) else {
            return false;
        };
        let x0 = first[0].min(last[0]);
        let z0 = first[1].min(last[1]);
        let w = (first[0].max(last[0]) - x0 + 1) as usize * px;
        let h = (first[1].max(last[1]) - z0 + 1) as usize * px;
        let mut region = vec![0u8; w * h * 4];
        for ty in 0..h {
            for tx in 0..w {
                let lx = x0 as usize + tx / px;
                let lz = z0 as usize + ty / px;
                let cell = lz * side_usize + lx;
                let id = self.ids.get(cell).copied().unwrap_or(0);
                let rgba = if id == 0 {
                    [0; 4]
                } else {
                    let shade = match key.slice {
                        Slice::Surface => {
                            let north = if cell >= side_usize {
                                self.heights[cell - side_usize]
                            } else {
                                self.heights[cell]
                            };
                            map_core::shade_index(self.heights[cell], north)
                        }
                        Slice::Flat(_) => 2,
                    };
                    states
                        .map_color_rgba(map_core::packed_pixel(id, shade))
                        .unwrap_or([0; 4])
                };
                let at = (ty * w + tx) * 4;
                region[at..at + 4].copy_from_slice(&rgba);
            }
        }
        host.update_dynamic_texture_region(
            &texture_id(),
            0,
            [(x0 as usize * px) as u32, (z0 as usize * px) as u32],
            [w as u32, h as u32],
            &region,
        )
        .is_ok()
    }
}

/// A fully transparent image, used to create the texture before the first scan finishes.
fn blank() -> Vec<u8> {
    vec![0u8; SIDE * SIDE * 4]
}

/// The host's block-state palette, or `None` when it has no game behind it.
fn palette(host: &dyn ClientHost) -> Option<BlockStates<'_>> {
    let states = host.block_states();
    // `map_color_rgba` answers `None` only without a game; id 0 decodes to transparent either
    // way, so one probe tells the two hosts apart without another read.
    states.map_color_rgba(0)?;
    Some(states)
}

/// Palette id of a block state, 0 for air, an unknown state or a colourless one.
fn palette_id(states: &BlockStates<'_>, state: Option<mod_api::BlockState>) -> u8 {
    let Some(state) = state else {
        return 0;
    };
    if states.is_air(state).unwrap_or(true) {
        return 0;
    }
    states.map_color(state).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_texture_is_a_transparent_full_size_image() {
        assert_eq!(blank().len(), SIDE * SIDE * 4);
        assert_eq!(blank().iter().filter(|b| **b != 0).count(), 0);
        assert!(TEX_ID.starts_with("atlas_map:dynamic/"));
    }
}

//! Pure map maths: the sampling window, the zoom, the circle mask, the tile grid and the HUD
//! layout. Nothing here touches the game, so every rule is unit-tested on a desktop.

/// Smallest side of the square the map samples, in blocks.
pub const MIN_SIZE: u32 = 32;
/// Largest side the map samples. A 128-block window is 16,384 cells; the rebuild splits that
/// over frames so a phone never stalls.
pub const MAX_SIZE: u32 = 128;
/// Side length of the texture the round map paints into. Every copy of one block this size
/// keeps is a crisper disc; the texture is one upload either way.
pub const TEX: u32 = 128;
/// GUI pixels the round map covers on screen.
pub const MAP_PX: f32 = 92.0;
/// Player choices, read live from the settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapPrefs {
    pub enabled: bool,
    pub corner: u32,
    pub cave_mode: bool,
    pub radar: bool,
    pub waypoint_beams: bool,
    pub show_names: bool,
    /// Whether slopes and water depth shade the map.
    pub hillshade: bool,
}

impl Default for MapPrefs {
    fn default() -> Self {
        Self {
            enabled: true,
            // Top right: clear of the hotbar and the jump button on a phone.
            corner: 1,
            cave_mode: false,
            radar: false,
            waypoint_beams: true,
            show_names: true,
            hillshade: true,
        }
    }
}

/// Read work one tick may spend, in blocks. Small enough that a phone never stalls a frame.
pub const CELLS_PER_TICK: usize = 1_024;
/// Ticks between two window rebuilds, so a fast-moving player never queues scan after scan.
pub const REBUILD_COOLDOWN: u64 = 2;
/// A window is rebuilt once the player has walked this far from its centre, in blocks. A quarter
/// of the window keeps the player near the middle without a rebuild every step.
pub const DRIFT_DIVISOR: i32 = 4;
/// The farthest a radar dot is ever drawn from the player, in blocks. A locked fairness limit:
/// nothing outside this circle is ever shown, whatever the map size.
pub const RADAR_BLOCKS: f64 = 96.0;
/// Blocks per map pixel, the five zoom steps (key `-` and `=`). 1 is the default: one block a
/// map pixel, so the disc shows about 64 blocks across.
pub const ZOOMS: [f32; 5] = [0.5, 0.75, 1.0, 1.5, 2.0];
/// The default zoom step's index in [`ZOOMS`].
pub const DEFAULT_ZOOM: usize = 2;

/// Texels one block of a window `side` blocks wide covers in the texture.
///
/// At one block a GUI pixel the window is the disc's own width and a block is one texel; a
/// zoomed-in window is narrower than the texture, so each block spreads over more texels and the
/// disc stays sharp. Zoomed out, a block is still one texel and the window just reads more land.
pub fn texels_per_window(blocks_per_gui_pixel: f32) -> u32 {
    // A zoomed-in window covers fewer blocks, so each one is worth more texels: the texture
    // stays the same size and the disc gets sharper instead of softer.
    let side = (MAP_PX * blocks_per_gui_pixel.max(0.001)).max(1.0);
    // Round up: a window that is a shade smaller than a whole texel still deserves the texel.
    ((TEX as f32 / side).ceil().max(1.0) as u32).min(8)
}

/// The side of the sampled window for a disc `map_px` GUI pixels wide at `blocks_per_pixel`.
///
/// This is the link between zoom and cost: at one block a pixel the window is the map's own
/// width, and a zoomed-out map reads more blocks with the same number of texels.
pub fn window_side(map_px: f32, blocks_per_pixel: f32) -> u32 {
    let side = (map_px * blocks_per_pixel).round() as i64;
    let clamped = side.clamp(i64::from(MIN_SIZE), i64::from(MAX_SIZE)) as u32;
    // An even side keeps the player on a texel centre.
    clamped - (clamped & 1)
}

/// How far the player may drift before the window is rebuilt.
pub fn drift_limit(side: u32) -> i32 {
    ((side as i32) / DRIFT_DIVISOR).max(4)
}

/// A zoom step index wrapped around the five steps.
pub fn zoom_step(current: usize, delta: i32) -> usize {
    let last = ZOOMS.len() as i32 - 1;
    (current as i32 + delta).clamp(0, last) as usize
}

/// Which layer the map reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slice {
    /// The walkable surface: each column's motion-blocking height.
    Surface,
    /// A flat slice at a fixed `y`, so a cave reads as a cave.
    Flat(i32),
}

/// Pick the slice for this frame.
///
/// A saved Y level always wins; otherwise cave mode follows the block under the player's feet,
/// and surface mode searches each column instead.
pub fn slice_for(cave_mode: bool, feet_y: i32, preset: Option<i32>) -> Slice {
    match preset {
        Some(y) => Slice::Flat(y),
        None if cave_mode => Slice::Flat(feet_y - 1),
        None => Slice::Surface,
    }
}

/// Sample window in world coordinates: `[min_x, min_z, side]`.
pub fn window(centre: [i32; 2], side: u32) -> [i32; 3] {
    let half = (side / 2) as i32;
    [centre[0] - half, centre[1] - half, side as i32]
}

/// Index of a cell inside the window, row-major from the north-west corner.
pub fn cell_index(local: [i32; 2], side: u32) -> Option<usize> {
    if local[0] < 0 || local[1] < 0 || local[0] >= side as i32 || local[1] >= side as i32 {
        return None;
    }
    Some(local[1] as usize * side as usize + local[0] as usize)
}

/// Whether a cell's centre is inside the round map. Cells outside stay transparent, so a square
/// window reads as a clean disc.
pub fn cell_in_circle(local: [i32; 2], side: u32) -> bool {
    let half = f64::from(side) / 2.0;
    let dx = f64::from(local[0]) + 0.5 - half;
    let dz = f64::from(local[1]) + 0.5 - half;
    dx * dx + dz * dz <= half * half
}

/// The map's rotation for a player yaw, in radians, clockwise positive (GUI y grows downwards).
/// A yaw of 0 faces south, so the disc turns a half turn to put south at the bottom.
pub fn heading_rotation(yaw_degrees: f32) -> f32 {
    let mut rot = std::f32::consts::PI - yaw_degrees.to_radians();
    while rot > std::f32::consts::PI {
        rot -= std::f32::consts::TAU;
    }
    while rot <= -std::f32::consts::PI {
        rot += std::f32::consts::TAU;
    }
    rot
}

/// Rotate a relative vector clockwise by `rot` radians, y growing downwards.
pub fn rotate(dx: f32, dz: f32, rot: f32) -> [f32; 2] {
    let (sin, cos) = rot.sin_cos();
    [dx * cos - dz * sin, dx * sin + dz * cos]
}

/// Screen-space point for a world column, relative to the disc centre, already rotated.
/// `None` when the column is outside the sampled window.
pub fn screen_point(
    centre: [i32; 2],
    side: u32,
    px_per_block: f32,
    rot: f32,
    world: [f64; 3],
) -> Option<[f32; 2]> {
    let half = f64::from(side) / 2.0;
    let dx = world[0] - f64::from(centre[0]);
    let dz = world[2] - f64::from(centre[1]);
    if dx.abs() > half || dz.abs() > half {
        return None;
    }
    Some(rotate(
        dx as f32 * px_per_block,
        dz as f32 * px_per_block,
        rot,
    ))
}

/// Distance in blocks between a point and the map centre.
pub fn distance(centre: [i32; 2], world: [f64; 3]) -> f64 {
    let dx = world[0] - f64::from(centre[0]);
    let dz = world[2] - f64::from(centre[1]);
    (dx * dx + dz * dz).sqrt()
}

/// One window's key: everything that makes a rebuild different from the last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ScanKey {
    /// The client level's serial, so the texture never mixes two worlds.
    pub epoch: u64,
    pub centre: [i32; 2],
    pub side: u32,
    pub slice: Slice,
    /// Whether slopes and water depth shade the picture. Part of the key so turning it off
    /// repaints at once instead of at the next move.
    pub hillshade: bool,
}

/// Whether `shown` is out of date for `wanted`, reading at most `drift` blocks of movement as
/// still-current (so standing still never rebuilds, and a slow walk rebuilds rarely).
pub fn is_stale(shown: ScanKey, wanted: ScanKey, drift: i32) -> bool {
    shown.epoch != wanted.epoch
        || shown.side != wanted.side
        || shown.slice != wanted.slice
        || shown.hillshade != wanted.hillshade
        || (shown.centre[0] - wanted.centre[0]).abs() > drift
        || (shown.centre[1] - wanted.centre[1]).abs() > drift
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_even_window_keeps_the_player_on_a_texel_centre() {
        for (map_px, zoom) in [(92.0, 0.5), (92.0, 0.75), (92.0, 1.0), (92.0, 1.5), (92.0, 2.0)] {
            let side = window_side(map_px, zoom);
            assert_eq!(side % 2, 0, "{zoom} blocks per pixel");
            assert!((MIN_SIZE..=MAX_SIZE).contains(&side), "{zoom} -> {side}");
        }
    }

    #[test]
    fn zooming_out_reads_more_blocks_and_zooming_in_less() {
        let near = window_side(MAP_PX, 0.5);
        let mid = window_side(MAP_PX, 1.0);
        let far = window_side(MAP_PX, 2.0);
        assert!(near < mid && mid < far, "{near} {mid} {far}");
        assert_eq!(mid, 92, "one block a pixel shows the disc's own width");
    }

    #[test]
    fn a_zoomed_in_map_is_sharper_not_blurrier() {
        // The property that matters: closer zooms never put fewer texels under a block, and at
        // least one zoom is sharper than the default. The exact count follows the disc width,
        // so it is not pinned here.
        // ZOOMS runs closest to farthest, so the count must never rise as you pull back.
        let default = texels_per_window(window_side(MAP_PX, 1.0) as f32 / MAP_PX);
        let mut previous = 8;
        for zoom in ZOOMS {
            let got = texels_per_window(window_side(MAP_PX, zoom) as f32 / MAP_PX);
            assert!(got <= previous, "{zoom} is sharper than the zoom before it");
            previous = got;
        }
        let closest = texels_per_window(window_side(MAP_PX, ZOOMS[0]) as f32 / MAP_PX);
        assert!(closest > default, "the closest zoom is the sharpest one");
        assert!(closest <= 8, "and stays inside the texture budget");
    }

    #[test]
    fn the_zoom_steps_stop_at_both_ends() {
        assert_eq!(zoom_step(DEFAULT_ZOOM, 1), 3);
        assert_eq!(zoom_step(0, -1), 0, "cannot zoom past the closest step");
        assert_eq!(zoom_step(4, 1), 4, "cannot zoom past the farthest");
        assert_eq!(ZOOMS[DEFAULT_ZOOM], 1.0, "the default is one block a pixel");
    }

    #[test]
    fn the_window_is_centred_on_the_player() {
        let side = window_side(MAP_PX, 1.0);
        let w = window([100, -40], side);
        assert_eq!(w[2] as u32, side);
        assert_eq!(w[0] + (side as i32) / 2, 100);
        assert_eq!(w[1] + (side as i32) / 2, -40);
    }

    #[test]
    fn drift_allows_a_step_or_two_but_not_a_walk() {
        let drift = drift_limit(92);
        assert!(drift >= 4, "stands still comfortably: {drift}");
        let shown = ScanKey {
            epoch: 1,
            centre: [0, 0],
            side: 92,
            slice: Slice::Surface,
            hillshade: true,
        };
        let mut wanted = shown;
        wanted.centre = [drift, -drift];
        assert!(!is_stale(shown, wanted, drift), "within the drift: no rebuild");
        wanted.centre = [drift + 1, 0];
        assert!(is_stale(shown, wanted, drift), "past the drift: rebuild");
    }

    #[test]
    fn a_new_world_or_slice_always_rebuilds() {
        let shown = ScanKey {
            epoch: 1,
            centre: [0, 0],
            side: 92,
            slice: Slice::Surface,
            hillshade: true,
        };
        let mut other = shown;
        other.epoch = 2;
        assert!(is_stale(shown, other, 100), "a new level reuses nothing");
        let mut flat = shown;
        flat.slice = Slice::Flat(-40);
        assert!(is_stale(shown, flat, 100), "a new slice reuses nothing");
        let mut unshaded = shown;
        unshaded.hillshade = false;
        assert!(
            is_stale(shown, unshaded, 100),
            "turning hill shading off repaints at once"
        );
    }

    #[test]
    fn cell_index_rejects_outside_cells() {
        assert_eq!(cell_index([0, 0], 64), Some(0));
        assert_eq!(cell_index([63, 63], 64), Some(4095));
        assert_eq!(cell_index([64, 0], 64), None);
        assert_eq!(cell_index([-1, 0], 64), None);
    }

    #[test]
    fn the_circle_keeps_centres_and_drops_corners() {
        let side = 64;
        assert!(cell_in_circle([32, 32], side));
        assert!(cell_in_circle([0, 32], side), "the west edge is on the rim");
        assert!(!cell_in_circle([0, 0], side), "the corner is outside the disc");
        let inside = (0..side)
            .flat_map(|x| (0..side).map(move |z| [x as i32, z as i32]))
            .filter(|c| cell_in_circle(*c, side))
            .count();
        let total = (side * side) as usize;
        assert!(inside > total * 70 / 100 && inside < total * 85 / 100);
    }

    #[test]
    fn facing_south_points_the_map_up() {
        let ahead = rotate(0.0, 1.0, heading_rotation(0.0));
        assert!(ahead[1] < -0.9, "south must land at the top: {ahead:?}");
        let west = rotate(-1.0, 0.0, heading_rotation(90.0));
        assert!(west[1] < -0.9, "west must land at the top: {west:?}");
        let north = rotate(0.0, -1.0, heading_rotation(180.0));
        assert!(north[1] < -0.9, "north must land at the top: {north:?}");
    }

    #[test]
    fn screen_point_centres_the_player_and_drops_far_columns() {
        let mid = screen_point([0, 0], 64, 1.0, 0.0, [0.0, 70.0, 0.0]).unwrap();
        assert!(mid[0].abs() < 0.001 && mid[1].abs() < 0.001);
        assert!(screen_point([0, 0], 64, 1.0, 0.0, [200.0, 70.0, 0.0]).is_none());
    }

    #[test]
    fn cave_slice_follows_the_feet_or_a_saved_level() {
        assert_eq!(slice_for(false, 40, None), Slice::Surface);
        assert_eq!(slice_for(true, 40, None), Slice::Flat(39));
        assert_eq!(slice_for(true, 40, Some(-12)), Slice::Flat(-12));
        assert_eq!(slice_for(false, 40, Some(-12)), Slice::Flat(-12));
    }
}

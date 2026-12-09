//! Pure map maths: sampling windows, heading rotation, circle masks, the cave slice picker and
//! the HUD layout. Nothing here touches the game, so every rule is unit-tested on a desktop.

/// Smallest side of the square the round map samples, in blocks.
pub const MIN_SIZE: u32 = 32;
/// Largest side the map samples. A 128-block window is 16,384 cells; the rebuild splits that
/// over frames so a phone never stalls.
pub const MAX_SIZE: u32 = 128;
/// Side length of the texture the round map paints into.
pub const TEX: u32 = 128;
/// GUI pixels the round map covers on screen.
pub const MAP_PX: f32 = 92.0;
/// Cells read per rebuild slice. 1,024 reads is a few milliseconds on a phone.
pub const CELLS_PER_TICK: usize = 1024;
/// The map recentres once the player is this far from the scan centre (or `side / 8`, if larger).
pub const MIN_DRIFT: i32 = 4;
/// The farthest a radar dot is ever drawn from the player, in blocks. A locked fairness limit:
/// nothing outside this circle is ever shown, whatever the map size.
pub const RADAR_BLOCKS: f64 = 96.0;
/// Ticks between two rebuilds, so a fast-moving player never queues scan after scan. The map
/// still recentres as soon as the cooldown allows, which reads as a steady refresh (~1–3 s).
pub const REBUILD_COOLDOWN: u64 = 10;

/// Player choices, read live from the settings page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MapPrefs {
    pub enabled: bool,
    pub map_size: u32,
    pub corner: u32,
    pub cave_mode: bool,
    pub radar: bool,
    pub waypoint_beams: bool,
    pub show_names: bool,
}

impl Default for MapPrefs {
    fn default() -> Self {
        Self {
            enabled: true,
            map_size: 64,
            corner: 1,
            cave_mode: false,
            radar: false,
            waypoint_beams: true,
            show_names: true,
        }
    }
}

impl MapPrefs {
    /// The window side rounded down to an even number inside `MIN_SIZE..=MAX_SIZE`, so the player
    /// cell sits exactly on a texel centre.
    pub fn side(self) -> u32 {
        let clamped = self.map_size.clamp(MIN_SIZE, MAX_SIZE);
        clamped - (clamped & 1)
    }

    /// Top-left corner of the square HUD map, given the GUI size and a margin.
    pub fn origin(self, gui: [f32; 2], tex: f32, margin: f32) -> [f32; 2] {
        let right = gui[0] - tex - margin;
        let bottom = gui[1] - tex - margin;
        match self.corner {
            0 => [margin, margin],
            2 => [margin, bottom],
            3 => [right, bottom],
            _ => [right, margin],
        }
    }

    /// How far the player may drift before the map rescans.
    pub fn drift_limit(self) -> i32 {
        (self.side() as i32 / 8).max(MIN_DRIFT)
    }
}

/// Which layer the map reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slice {
    /// The walkable surface: each column's motion-blocking height.
    Surface,
    /// A flat slice at a fixed `y`, so a cave reads as a cave.
    Flat(i32),
}

/// Pick the slice for this frame. Cave mode follows the player's feet unless a saved Y level is
/// active; surface mode searches each column instead.
pub fn slice_for(prefs: MapPrefs, feet_y: i32, preset: Option<i32>) -> Slice {
    match preset {
        // A saved Y level from the waypoint screen always wins.
        Some(y) => Slice::Flat(y),
        // Otherwise cave mode follows the block under the player's feet.
        None if prefs.cave_mode => Slice::Flat(feet_y - 1),
        None => Slice::Surface,
    }
}

/// Sample window in world coordinates: `[min_x, min_z, side]`.
pub fn window(center: [i32; 2], side: u32) -> [i32; 3] {
    let half = (side / 2) as i32;
    [center[0] - half, center[1] - half, side as i32]
}

/// Texture index of a cell inside the window, row-major from the north-west corner.
pub fn cell_index(local: [i32; 2], side: u32) -> Option<usize> {
    if local[0] < 0 || local[1] < 0 || local[0] >= side as i32 || local[1] >= side as i32 {
        return None;
    }
    Some(local[1] as usize * side as usize + local[0] as usize)
}

/// Whether a cell's centre is inside the round map. Cells outside stay transparent, so a
/// rotated square texture reads as a clean disc.
pub fn cell_in_circle(local: [i32; 2], side: u32) -> bool {
    let half = f64::from(side) / 2.0;
    let dx = f64::from(local[0]) + 0.5 - half;
    let dz = f64::from(local[1]) + 0.5 - half;
    dx * dx + dz * dz <= half * half
}

/// Texture pixels each cell covers (1, 2 or 4 for sides 128, 64 or 32).
pub fn cell_px(side: u32) -> u32 {
    (TEX / side.clamp(1, TEX)).max(1)
}

/// Texture row a cell row starts at.
#[cfg(test)]
pub fn tex_row(row: usize, side: u32) -> usize {
    row * cell_px(side) as usize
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

/// The shade index Minecraft's own maps use (0..=3), from a column and its neighbour: higher
/// ground is brighter. Pass to `map_color_rgba(id * 4 + index)`.
pub fn shade_index(height: i32, neighbour: i32) -> u8 {
    match height - neighbour {
        d if d > 1 => 2,
        1 => 1,
        0 => 0,
        _ => 3,
    }
}

/// Packed map pixel: palette id and shade index.
pub fn packed_pixel(id: u8, shade: u8) -> u8 {
    id.saturating_mul(4).saturating_add(shade & 3)
}

/// Screen-space point for a world column, relative to the disc centre, already rotated.
/// `None` when the column is outside the sampled window.
pub fn screen_point(
    center: [i32; 2],
    side: u32,
    px_per_block: f32,
    rot: f32,
    world: [f64; 3],
) -> Option<[f32; 2]> {
    let half = f64::from(side) / 2.0;
    let dx = world[0] - f64::from(center[0]);
    let dz = world[2] - f64::from(center[1]);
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
pub fn distance(center: [i32; 2], world: [f64; 3]) -> f64 {
    let dx = world[0] - f64::from(center[0]);
    let dz = world[2] - f64::from(center[1]);
    (dx * dx + dz * dz).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_prefs_fit_the_phone_hud() {
        let p = MapPrefs::default();
        assert!(p.enabled);
        assert_eq!(p.side() % 2, 0, "even side keeps the player on a texel centre");
        assert!(p.side() >= MIN_SIZE && p.side() <= MAX_SIZE);
        let origin = p.origin([854.0, 480.0], MAP_PX, 6.0);
        assert!(origin[0] >= 0.0 && origin[0] + MAP_PX <= 854.0);
        assert!(origin[1] >= 0.0 && origin[1] + MAP_PX <= 480.0);
    }

    #[test]
    fn every_corner_stays_on_screen() {
        let mut p = MapPrefs::default();
        for corner in 0..4 {
            p.corner = corner;
            let o = p.origin([800.0, 400.0], MAP_PX, 6.0);
            assert!(o[0] >= 0.0 && o[0] + MAP_PX <= 800.0);
            assert!(o[1] >= 0.0 && o[1] + MAP_PX <= 400.0);
        }
    }

    #[test]
    fn window_is_centred_and_even() {
        let side = MapPrefs::default().side();
        let w = window([100, -40], side);
        assert_eq!(w[2] as u32, side);
        assert_eq!(w[0] + (side as i32) / 2, 100);
        assert_eq!(w[1] + (side as i32) / 2, -40);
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
        assert!(!cell_in_circle([63, 0], side));
        let inside = (0..side)
            .flat_map(|x| (0..side).map(move |z| [x as i32, z as i32]))
            .filter(|c| cell_in_circle(*c, side))
            .count();
        let total = (side * side) as usize;
        assert!(inside > total * 70 / 100 && inside < total * 85 / 100);
    }

    #[test]
    fn texels_track_the_cell_size() {
        assert_eq!(cell_px(128), 1);
        assert_eq!(cell_px(64), 2);
        assert_eq!(cell_px(32), 4);
        assert_eq!(tex_row(3, 64), 6);
        assert_eq!(tex_row(3, 128), 3);
    }

    #[test]
    fn facing_south_points_the_map_up() {
        // Yaw 0 faces south (+Z); the map turns half a turn so the view leads upwards.
        let rot = heading_rotation(0.0);
        let ahead = rotate(0.0, 1.0, rot);
        assert!(ahead[1] < -0.9, "south must land at the top: {ahead:?}");
        // Yaw 90 faces west (-X); west must also lead.
        let rot = heading_rotation(90.0);
        let west = rotate(-1.0, 0.0, rot);
        assert!(west[1] < -0.9, "west must land at the top: {west:?}");
        // North (yaw 180) leads as well.
        let rot = heading_rotation(180.0);
        let north = rotate(0.0, -1.0, rot);
        assert!(north[1] < -0.9, "north must land at the top: {north:?}");
    }

    #[test]
    fn higher_ground_is_brighter() {
        assert!(shade_index(70, 64) > shade_index(64, 64));
        assert!(shade_index(64, 70) > shade_index(64, 64));
        assert_eq!(packed_pixel(12, 2), 50);
    }

    #[test]
    fn screen_point_centres_the_player_and_drops_far_columns() {
        let center = [0, 0];
        let side = 64;
        let mid = screen_point(center, side, 1.0, 0.0, [0.0, 70.0, 0.0]).unwrap();
        assert!(mid[0].abs() < 0.001 && mid[1].abs() < 0.001);
        assert!(screen_point(center, side, 1.0, 0.0, [200.0, 70.0, 0.0]).is_none());
    }

    #[test]
    fn cave_slice_follows_the_feet_or_a_saved_level() {
        let mut p = MapPrefs::default();
        assert_eq!(slice_for(p, 40, None), Slice::Surface);
        p.cave_mode = true;
        assert_eq!(slice_for(p, 40, None), Slice::Flat(39));
        assert_eq!(slice_for(p, 40, Some(-12)), Slice::Flat(-12));
        let surface = MapPrefs {
            cave_mode: false,
            ..MapPrefs::default()
        };
        assert_eq!(slice_for(surface, 40, Some(-12)), Slice::Flat(-12));
    }
}

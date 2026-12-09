//! Turning explored columns into map pixels.
//!
//! Relief comes from the heights around each column: light falls from the north-west, a little
//! above the horizon, so a hill's north-west face brightens and its south-east face darkens. Water
//! sinks darker with depth, high ground lifts a touch, and the time of day cools and dims the
//! whole picture at night instead of blacking it out.
//!
//! The shading follows Frontier by Zekrenlight (MIT, <https://github.com/Zekrenlight/frontier>),
//! whose `shade.rs` shades the same way.

/// What an unexplored spot looks like: fully transparent, so the disc's own backing shows.
pub const UNKNOWN: u32 = 0x00_00_0000;

/// Pack `a`, `r`, `g`, `b` into ARGB.
pub fn argb(a: u32, r: u32, g: u32, b: u32) -> u32 {
    (a.min(255) << 24) | (r.min(255) << 16) | (g.min(255) << 8) | b.min(255)
}

/// The three channels of `0xRRGGBB`, as `f32` for shading.
pub fn channels(rgb: u32) -> [f32; 3] {
    [
        ((rgb >> 16) & 0xFF) as f32,
        ((rgb >> 8) & 0xFF) as f32,
        (rgb & 0xFF) as f32,
    ]
}

/// The direction the shading light comes from: north-west, a little above the horizon.
const LIGHT: [f32; 3] = [-0.55, -0.55, 0.63];
/// The steepest a slope may brighten or darken the map.
const BRIGHTEST: f32 = 1.32;
const DARKEST: f32 = 0.62;

/// How the light falls on the map.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Light {
    /// The sky's share: 1 at noon, about 0.35 at midnight.
    pub sky: f32,
    /// Whether slopes and water depth shade the picture.
    pub relief: bool,
}

impl Light {
    /// Daylight with relief on: what a preview and a picture export use.
    pub const FULL: Self = Self {
        sky: 1.0,
        relief: true,
    };

    /// A flat, unshaded read, for the cave layer where height says nothing.
    pub const FLAT: Self = Self {
        sky: 1.0,
        relief: false,
    };
}

/// The sky's brightness for a day time (ticks, 0 is sunrise).
///
/// A smooth rise and fall with short dusk and dawn, kept above 0.35 so the map stays readable at
/// night.
pub fn sky_light(day_time: i64) -> f32 {
    let t = day_time.rem_euclid(24_000) as f32 / 24_000.0;
    // Height of the sun: 1 at noon (t = 0.25), -1 at midnight (t = 0.75).
    let sun = (std::f32::consts::TAU * (t - 0.25)).cos();
    let day = ((sun + 0.2) / 0.5).clamp(0.0, 1.0);
    let day = day * day * (3.0 - 2.0 * day);
    0.35 + 0.65 * day
}

/// One map pixel (ARGB) for a column, with the heights of the columns `step` blocks west, east,
/// north and south of it (a column's own height stands in for an unknown neighbour).
pub fn pixel(
    rgb: u32,
    water_depth: u32,
    height: i32,
    west: i32,
    east: i32,
    north: i32,
    south: i32,
    step: f32,
    light: Light,
) -> u32 {
    let mut colour = channels(rgb);
    let mut bright = 1.0f32;
    if water_depth > 0 {
        // Shallow water shows lighter; deep water sinks to about half.
        let depth = (water_depth as f32).min(30.0) / 30.0;
        bright *= 1.12 - 0.55 * depth.sqrt();
    } else if light.relief {
        let dx = (east - west) as f32 / (2.0 * step);
        let dz = (south - north) as f32 / (2.0 * step);
        // The surface normal of the slope; the last component is "up". Ground that rises to the
        // east has its normal leaning east (and away from the north-west light), so it darkens.
        let normal = [dx, dz, 1.0];
        let length = (normal[0] * normal[0] + normal[1] * normal[1] + normal[2] * normal[2]).sqrt();
        let lambert = (normal[0] * LIGHT[0] + normal[1] * LIGHT[1] + normal[2] * LIGHT[2]) / length;
        // A flat column lands on LIGHT[2], so it stays at 1.0 and only slopes move.
        bright *= (1.0 + (lambert - LIGHT[2]) * 1.1).clamp(DARKEST, BRIGHTEST);
        // High ground a touch lighter, low ground a touch darker; never more than a tenth.
        bright *= 1.0 + ((height - 64) as f32 / 700.0).clamp(-0.07, 0.09);
    }
    let sky = light.sky.clamp(0.0, 1.0);
    // Night cools the colours as it darkens them, so a night map reads blue, not black.
    let night = 1.0 - sky;
    let cool = [1.0 - 0.18 * night, 1.0 - 0.08 * night, 1.0 + 0.06 * night];
    for (index, value) in colour.iter_mut().enumerate() {
        *value = (*value * bright * sky * cool[index]).clamp(0.0, 255.0);
    }
    argb(
        255,
        colour[0] as u32,
        colour[1] as u32,
        colour[2] as u32,
    )
}

/// A cave pixel: the found floor, darker the further below the player it lies.
pub fn cave_pixel(rgb: u32, below: i32) -> u32 {
    let factor = (1.0 - (below.max(0) as f32) * 0.035).clamp(0.4, 1.0);
    let colour = channels(rgb);
    argb(
        255,
        (colour[0] * factor) as u32,
        (colour[1] * factor) as u32,
        (colour[2] * factor) as u32,
    )
}

/// A cave-mode spot that is solid rock all the way down: the dark you cannot see behind.
pub const CAVE_ROCK: u32 = 0xFF_1C_1A_1E;

#[cfg(test)]
mod tests {
    use super::*;

    fn grey(value: u32) -> u32 {
        (value << 16) | (value << 8) | value
    }

    fn green(pixel: u32) -> u32 {
        (pixel >> 8) & 0xFF
    }

    #[test]
    fn light_is_brightest_at_noon_and_never_black() {
        assert!((sky_light(6_000) - 1.0).abs() < 1e-3, "noon is full light");
        assert!((sky_light(18_000) - 0.35).abs() < 1e-3, "midnight is the floor");
        assert!(sky_light(0) > 0.35 && sky_light(0) < 1.0, "dawn is between");
        assert!(sky_light(24_000 + 6_000) == sky_light(6_000), "the day wraps");
    }

    #[test]
    fn slopes_facing_the_light_are_brighter_the_other_way_darker() {
        let flat = pixel(grey(128), 0, 64, 64, 64, 64, 64, 1.0, Light::FULL);
        // A one-block step up to the west and north: the face leans into the light.
        let lit = pixel(grey(128), 0, 64, 65, 64, 65, 64, 1.0, Light::FULL);
        // A one-block step up to the east and south: the face leans away from it.
        let shaded = pixel(grey(128), 0, 64, 64, 65, 64, 65, 1.0, Light::FULL);
        assert!(green(lit) > green(flat), "lit {lit:08x} vs flat {flat:08x}");
        assert!(green(flat) > green(shaded), "flat {flat:08x} vs shaded {shaded:08x}");
    }

    #[test]
    fn a_flat_column_is_not_shaded_away() {
        let flat = pixel(grey(100), 0, 64, 64, 64, 64, 64, 1.0, Light::FULL);
        assert_eq!(flat, argb(255, 100, 100, 100));
    }

    #[test]
    fn deep_water_is_darker() {
        let shallow = pixel(grey(128), 1, 62, 0, 0, 0, 0, 1.0, Light::FULL);
        let deep = pixel(grey(128), 25, 62, 0, 0, 0, 0, 1.0, Light::FULL);
        assert!(green(deep) < green(shallow), "deep {deep:08x} shallow {shallow:08x}");
    }

    #[test]
    fn night_dims_and_cools_the_same_colour() {
        let day = pixel(grey(200), 0, 64, 64, 64, 64, 64, 1.0, Light::FULL);
        let night = pixel(
            grey(200),
            0,
            64,
            64,
            64,
            64,
            64,
            1.0,
            Light {
                sky: 0.35,
                relief: true,
            },
        );
        let (r, g, b) = ((night >> 16) & 0xFF, (night >> 8) & 0xFF, night & 0xFF);
        assert!(g < green(day), "night is darker");
        assert!(b > r, "night leans blue: {night:08x}");
    }

    #[test]
    fn high_ground_lifts_and_low_ground_sinks_a_little() {
        // A slope, so the relief branch runs; the lift is on top of it.
        let low = pixel(grey(128), 0, -60, 65, 64, 65, 64, 1.0, Light::FULL);
        let high = pixel(grey(128), 0, 200, 65, 64, 65, 64, 1.0, Light::FULL);
        assert!(green(high) > green(low), "high {high:08x} low {low:08x}");
        // The lift stays small: at most about a tenth of the colour, on top of the slope's own.
        assert!(green(high) - green(low) < 30, "lift {}", green(high) - green(low));
    }

    #[test]
    fn the_cave_layer_darkens_with_depth_below_the_feet() {
        let same = cave_pixel(0x80_8080, 0);
        let deep = cave_pixel(0x80_8080, 30);
        assert!(green(deep) < green(same));
        assert_eq!(same, argb(255, 128, 128, 128));
    }
}

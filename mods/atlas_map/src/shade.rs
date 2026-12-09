//! Turning explored columns into map pixels.
//!
//! Relief comes from the heights around each column: light falls from the north-west, a little
//! above the horizon, so a hill's north-west face brightens and its south-east face darkens. Water
//! sinks darker with depth, high ground lifts a touch, and the time of day cools and dims the
//! whole picture at night instead of blacking it out.
//!
//! The shading follows Frontier by Zekrenlight (MIT, <https://github.com/Zekrenlight/frontier>),
//! whose `shade.rs` shades the same way.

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
    /// Daylight with relief on: what the disc draws on a lit surface.
    pub const FULL: Self = Self {
        sky: 1.0,
        relief: true,
    };
}

/// One column of ground, packed for shading: its colour, its depth, its height and the heights
/// of its four neighbours (a column's own height stands in for an unknown one).
#[derive(Clone, Copy)]
pub struct Cell {
    pub rgb: u32,
    pub water_depth: u32,
    pub height: i32,
    pub west: i32,
    pub east: i32,
    pub north: i32,
    pub south: i32,
}

/// One map pixel (ARGB) for a column, `step` blocks between neighbouring columns.
pub fn pixel(cell: Cell, step: f32, light: Light) -> u32 {
    let Cell {
        rgb,
        water_depth,
        height,
        west,
        east,
        north,
        south,
    } = cell;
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

/// A cave-mode spot that is solid rock all the way down: the dark you cannot see behind.
pub const CAVE_ROCK: u32 = 0xFF1C1A1E;

#[cfg(test)]
mod tests {
    use super::*;

    fn grey(value: u32) -> u32 {
        (value << 16) | (value << 8) | value
    }

    fn green(pixel: u32) -> u32 {
        (pixel >> 8) & 0xFF
    }

    /// A column of `rgb` at `height`, its neighbours `step` away.
    fn cell(rgb: u32, water_depth: u32, height: i32, west: i32, east: i32, north: i32, south: i32) -> Cell {
        Cell {
            rgb,
            water_depth,
            height,
            west,
            east,
            north,
            south,
        }
    }

    #[test]
    fn slopes_facing_the_light_are_brighter_the_other_way_darker() {
        let flat = pixel(cell(grey(128), 0, 64, 64, 64, 64, 64), 1.0, Light::FULL);
        // A one-block step up to the west and north: the face leans into the light.
        let lit = pixel(cell(grey(128), 0, 64, 65, 64, 65, 64), 1.0, Light::FULL);
        // A one-block step up to the east and south: the face leans away from it.
        let shaded = pixel(cell(grey(128), 0, 64, 64, 65, 64, 65), 1.0, Light::FULL);
        assert!(green(lit) > green(flat), "lit {lit:08x} vs flat {flat:08x}");
        assert!(green(flat) > green(shaded), "flat {flat:08x} vs shaded {shaded:08x}");
    }

    #[test]
    fn a_flat_column_is_not_shaded_away() {
        let flat = pixel(cell(grey(100), 0, 64, 64, 64, 64, 64), 1.0, Light::FULL);
        assert_eq!(flat, argb(255, 100, 100, 100));
    }

    #[test]
    fn deep_water_is_darker() {
        let shallow = pixel(cell(grey(128), 1, 62, 0, 0, 0, 0), 1.0, Light::FULL);
        let deep = pixel(cell(grey(128), 25, 62, 0, 0, 0, 0), 1.0, Light::FULL);
        assert!(green(deep) < green(shallow), "deep {deep:08x} shallow {shallow:08x}");
    }

    #[test]
    fn a_half_lit_sky_sits_between_noon_and_midnight() {
        let at = |sky: f32| {
            let pixel = pixel(
                cell(grey(200), 0, 64, 64, 64, 64, 64),
                1.0,
                Light { sky, relief: true },
            );
            (pixel >> 8) & 0xFF
        };
        assert!(at(1.0) > at(0.6), "noon is brighter than dusk");
        assert!(at(0.6) > at(0.35), "dusk is brighter than midnight");
    }

    #[test]
    fn night_dims_and_cools_the_same_colour() {
        let day = pixel(cell(grey(200), 0, 64, 64, 64, 64, 64), 1.0, Light::FULL);
        let night = pixel(
            cell(grey(200), 0, 64, 64, 64, 64, 64),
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
        let low = pixel(cell(grey(128), 0, -60, 65, 64, 65, 64), 1.0, Light::FULL);
        let high = pixel(cell(grey(128), 0, 200, 65, 64, 65, 64), 1.0, Light::FULL);
        assert!(green(high) > green(low), "high {high:08x} low {low:08x}");
        // The lift stays small: at most about a tenth of the colour, on top of the slope's own.
        assert!(green(high) - green(low) < 30, "lift {}", green(high) - green(low));
    }

}

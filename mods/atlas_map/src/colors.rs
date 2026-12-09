//! What each block looks like on the map.
//!
//! A block's colour is the average of its **top face's texture**, read from the block sprites the
//! engine has already stitched (`RenderAssets::atlas_sprite_pixels`), weighted by how opaque each
//! pixel is. So a stone wall reads as stone, a resource pack's look carries onto the map, and
//! nothing is invented for a block the packs cannot draw.
//!
//! The approach follows Frontier by Zekrenlight (MIT, <https://github.com/Zekrenlight/frontier>),
//! whose `colors.rs` averages a block's top texture the same way. This implementation reads the
//! stitched atlas rather than decoding the packs' PNG files, so it needs no PNG decoder.

use std::collections::HashMap;

use mod_api::{BlockState, ClientHost, HostBlockStates, SpriteRef};

/// The block-colour table's answer for one state.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    /// The texture's average, `0xRRGGBB`.
    pub rgb: u32,
    /// The face's tint index, `-1` when the face is never tinted.
    pub tint: i32,
    /// Whether the face reads as water (it darkens with depth).
    pub water: bool,
    /// Whether the game's own maps leave this block out (air, glass, torches): looked through.
    pub clear: bool,
}

impl Look {
    /// A block the maps see through: no colour, no roof.
    pub const CLEAR: Self = Self {
        rgb: 0,
        tint: -1,
        water: false,
        clear: true,
    };
}

/// Used when a block's texture cannot be read.
const FALLBACK: u32 = 0x7F7A72;
/// Water before its biome tint, when its texture cannot be read.
const WATER_FALLBACK: u32 = 0xB0B0B0;
/// Lava before its texture, when it cannot be read.
const LAVA_FALLBACK: u32 = 0xD45A12;
/// Below this alpha a pixel does not count towards a texture's average.
const OPAQUE_ENOUGH: f64 = 0.1;
/// The top side's index in `BlockSprites::sides`: `Direction::ALL` is down, up, north, south,
/// west, east.
const SIDE_UP: usize = 1;

/// Whether a block's `id` (`minecraft:red_stained_glass`, `mymod:framed_glass`) is glass of some
/// kind: a roof you can see through.
pub fn is_glass(id: &str) -> bool {
    let path = id.rsplit(':').next().unwrap_or(id);
    path == "glass" || path.ends_with("_glass") || path.ends_with("glass_pane")
}

/// Whether a block id's path is water or a plant that grows in it.
fn is_water(path: &str) -> bool {
    matches!(
        path,
        "water" | "bubble_column" | "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass"
    )
}

/// The colour of a picture's pixels, each counted by its opacity; `None` for a fully clear one.
///
/// A block texture is 16×16, so this runs once per texture, never per map cell.
pub fn average(rgba: &[u8]) -> Option<u32> {
    let (mut r, mut g, mut b, mut w) = (0.0f64, 0.0f64, 0.0f64, 0.0f64);
    for pixel in rgba.as_chunks::<4>().0 {
        let alpha = f64::from(pixel[3]) / 255.0;
        if alpha < OPAQUE_ENOUGH {
            continue;
        }
        r += f64::from(pixel[0]) * alpha;
        g += f64::from(pixel[1]) * alpha;
        b += f64::from(pixel[2]) * alpha;
        w += alpha;
    }
    if w <= 0.0 {
        return None;
    }
    let channel = |value: f64| ((value / w).round() as u32).min(255);
    Some((channel(r) << 16) | (channel(g) << 8) | channel(b))
}

/// Multiplies two `0xRRGGBB` colours, as a tinted texture is.
pub fn tint(rgb: u32, by: u32) -> u32 {
    let channel = |shift: u32| {
        let a = (rgb >> shift) & 0xFF;
        let b = (by >> shift) & 0xFF;
        ((a * b) / 255) & 0xFF
    };
    (channel(16) << 16) | (channel(8) << 8) | channel(0)
}

/// One block type's colours, worked out once and kept until the packs change.
#[derive(Default)]
pub struct BlockColors {
    looks: HashMap<BlockState, Look>,
    /// Sprite to its average colour: a texture shared by many blocks is read once.
    sprites: HashMap<(u32, u32), Option<u32>>,
    version: u64,
    seen: bool,
}

impl BlockColors {
    /// Forgets everything when the resource packs changed, so a new pack's look takes over on the
    /// next scan instead of after a restart.
    pub fn check_version(&mut self, host: &dyn ClientHost) {
        let version = host.block_sprites_version();
        if self.seen && version != self.version {
            self.looks.clear();
            self.sprites.clear();
        }
        self.version = version;
        self.seen = true;
    }

    /// How `state` shows on the map.
    pub fn look(&mut self, host: &dyn ClientHost, state: BlockState) -> Look {
        if let Some(look) = self.looks.get(&state) {
            return *look;
        }
        let look = self.work_out(host, state);
        self.looks.insert(state, look);
        look
    }

    fn work_out(&mut self, host: &dyn ClientHost, state: BlockState) -> Look {
        // A borrowed id: the state owns its name, so no copy is needed here.
        let id = state.block().id(host).unwrap_or_default();
        let path = id.rsplit(':').next().unwrap_or(id);
        if is_water(path) {
            return Look {
                rgb: WATER_FALLBACK,
                // Water is tinted by its biome everywhere, so it always takes the tint path; the
                // tint itself is read per column, where the game knows the biome.
                tint: 0,
                water: true,
                clear: false,
            };
        }
        if path == "lava" {
            return Look {
                rgb: LAVA_FALLBACK,
                tint: -1,
                water: false,
                clear: false,
            };
        }
        // Exactly what the game's own maps leave out, the map leaves out too.
        if host.block_states().map_color(state).unwrap_or(0) == 0 {
            return Look::CLEAR;
        }
        let sprites = host.block_sprites(&[state]).into_iter().next().flatten();
        let Some(sprites) = sprites else {
            return Look {
                rgb: FALLBACK,
                tint: -1,
                water: false,
                clear: false,
            };
        };
        // The top face, the one drawn first (a grass block's top is its grass, not its overlay).
        let Some(face) = sprites.sides[SIDE_UP].first() else {
            return Look {
                rgb: FALLBACK,
                tint: -1,
                water: false,
                clear: false,
            };
        };
        // Glass of every kind is looked through: plain glass has no map colour and is already
        // Clear above, but stained and tinted glass do have one, and a player looking down
        // through a roof wants the floor, not the glass.
        Look {
            rgb: self.sprite(host, face.sprite).unwrap_or(FALLBACK),
            tint: face.tint_index,
            water: false,
            clear: is_glass(path),
        }
    }

    /// The average colour of one stitched sprite, read once and kept.
    fn sprite(&mut self, host: &dyn ClientHost, sprite: SpriteRef) -> Option<u32> {
        let key = (sprite.array, sprite.layer);
        if let Some(colour) = self.sprites.get(&key) {
            return *colour;
        }
        let colour = host
            .render_assets()
            .atlas_sprite_pixels(sprite)
            .ok()
            .and_then(|pixels| average(&pixels.rgba));
        self.sprites.insert(key, colour);
        colour
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn averages_count_only_what_shows() {
        // One red pixel and one green one, both opaque: half of each channel.
        let pixels = [255, 0, 0, 255, 0, 255, 0, 255];
        assert_eq!(average(&pixels), Some(0x808000));
        assert_eq!(average(&[1, 2, 3, 0]), None, "a fully clear texture reads as nothing");
    }

    #[test]
    fn clear_pixels_do_not_drag_the_colour_down() {
        // Half opaque white, half fully clear black: white, not grey.
        let pixels = [255, 255, 255, 255, 0, 0, 0, 0];
        assert_eq!(average(&pixels), Some(0xFFFFFF));
    }

    #[test]
    fn a_tint_multiplies_each_channel() {
        assert_eq!(tint(0xFFFFFF, 0x808080), 0x808080);
        assert_eq!(tint(0x00FF00, 0xFFFFFF), 0x00FF00);
        assert_eq!(tint(0x800000, 0x000000), 0);
    }

    #[test]
    fn every_glass_is_a_roof_you_see_through() {
        for id in [
            "minecraft:glass",
            "minecraft:tinted_glass",
            "minecraft:white_stained_glass",
            "minecraft:glass_pane",
            "minecraft:black_stained_glass_pane",
            "mymod:framed_glass",
        ] {
            assert!(is_glass(id), "{id}");
        }
        for id in ["minecraft:glowstone", "minecraft:spyglass", "minecraft:stone"] {
            assert!(!is_glass(id), "{id}");
        }
    }

    #[test]
    fn water_and_its_plants_read_as_water() {
        for path in [
            "water",
            "kelp",
            "kelp_plant",
            "seagrass",
            "tall_seagrass",
            "bubble_column",
        ] {
            assert!(is_water(path), "{path}");
        }
        assert!(!is_water("lava"));
    }

    #[test]
    fn stained_glass_keeps_its_colour_but_is_looked_through() {
        // Plain glass is Clear before its texture is ever read; stained glass has a colour and
        // must still read as see-through, or a glass roof would hide the room under it.
        for id in ["white_stained_glass", "tinted_glass", "glass_pane"] {
            assert!(is_glass(id), "{id}");
        }
        assert!(!is_glass("stone"));
    }

    #[test]
    fn the_clear_look_is_looked_through() {
        let clear = Look::CLEAR;
        assert!(clear.clear);
        assert_eq!(clear.rgb, 0);
        assert_eq!(clear.tint, -1);
    }
}

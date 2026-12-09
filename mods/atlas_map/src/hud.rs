//! The map on screen: a dark disc, the round texture turned with the player, the compass
//! letter, waypoint dots with distance labels, and the opt-in radar.
//!
//! Everything here is drawing over the finished texture except the radar, which asks the client
//! for the tracked entities inside the drawn circle — never outside it, and never for blocks the
//! client does not already hold.

use std::ops::ControlFlow;

use mod_api::client::hud_layout::PoseOp;
use mod_api::{
    ClientHost, GuiBlitRegion, GuiCanvas, GuiDrawError, GuiVertex, MobCategory,
    RenderGuiPostEvent, Text,
};

use crate::map_core::{self, MapPrefs, MAP_PX, RADAR_BLOCKS};
use crate::sampler::SIDE;
use crate::text;

/// Gap between the disc and the screen edge, in GUI pixels.
const MARGIN: f32 = 6.0;
/// Half-side of a waypoint or radar dot, in GUI pixels.
const DOT: f32 = 1.6;
/// Most radar dots drawn in one frame, so a crowded village never costs a frame.
const MAX_DOTS: usize = 24;
/// Waypoint labels drawn at once: the nearest few, so the disc stays readable on a phone.
const MAX_LABELS: usize = 3;
/// The dark disc behind the texture.
const BACKING: u32 = 0xD8_10_16_1C;
/// The rim ring.
const RING: u32 = 0xC0_4A_94_6A;

/// One dot: where it sits relative to the disc centre, and its colour.
#[derive(Clone, Copy)]
struct Dot {
    at: [f32; 2],
    argb: u32,
}

/// Draw this frame's map. Returns silently when there is nothing to draw yet.
pub fn draw(
    host: &dyn ClientHost,
    event: &mut RenderGuiPostEvent<'_>,
    core: &crate::Core,
    prefs: MapPrefs,
) {
    let Some(shown) = core.painter.shown() else {
        return;
    };
    let Some(player) = host.local_player() else {
        return;
    };
    let entity = player.entity();
    let Some(pos) = entity.position(host) else {
        return;
    };
    let yaw = entity.rotation(host).map_or(0.0, |rotation| rotation[0]);

    let [gui_w, gui_h] = event.draw.size();
    if gui_w < MAP_PX + MARGIN * 2.0 || gui_h < MAP_PX + MARGIN * 2.0 {
        return;
    }
    let origin = prefs.origin([gui_w, gui_h], MAP_PX, MARGIN);
    let centre = [origin[0] + MAP_PX / 2.0, origin[1] + MAP_PX / 2.0];
    let radius = MAP_PX / 2.0;
    let rot = map_core::heading_rotation(yaw);
    let side = shown.side.max(1);
    let px_per_block = MAP_PX / side as f32;
    let blocks_radius = f64::from(side) / 2.0;

    // One slow breath for every waypoint dot, so a still map still reads as "alive".
    let ticks = host.gui_ticks().rem_euclid(120) as f32;
    let breath = (ticks * 0.09).sin() * 0.5 + 0.5;
    let dot_alpha = (170.0 + 70.0 * breath) as u32;

    let mut dots: Vec<Dot> = Vec::new();
    let mut labels: Vec<(f32, [f32; 2], String)> = Vec::new();
    for wp in core.book.list(&core.dimension) {
        let world = [
            f64::from(wp.x) + 0.5,
            f64::from(wp.y),
            f64::from(wp.z) + 0.5,
        ];
        let on_map = map_core::screen_point(shown.center, side, px_per_block, rot, world);
        let at = on_map.unwrap_or_else(|| rim(shown.center, rot, radius, world));
        let alpha = if on_map.is_some() { dot_alpha } else { 130 };
        dots.push(Dot {
            at,
            argb: (alpha << 24) | (wp.argb & 0x00FF_FFFF),
        });
        let distance = map_core::distance(
            [pos[0] as i32, pos[2] as i32],
            [f64::from(wp.x), 0.0, f64::from(wp.z)],
        );
        labels.push((
            distance as f32,
            at,
            format!("{} {}", wp.name, distance_text(distance)),
        ));
    }
    labels.sort_by(|a, b| a.0.total_cmp(&b.0));
    labels.truncate(MAX_LABELS);

    if prefs.radar {
        radar(host, shown.center, side, blocks_radius, rot, px_per_block, pos, &mut dots);
    }

    let tex = crate::sampler::texture_id();
    let src = [SIDE as i32, SIDE as i32];
    // The whole disc is one drawing group: a refusal drops it rather than half of it.
    let _ = event.draw.draw_gui(&mut |canvas| {
        disc(canvas, centre, radius)?;
        canvas.scope(
            &[
                PoseOp::Translate(centre[0], centre[1]),
                PoseOp::Rotate(rot),
                PoseOp::Translate(-centre[0], -centre[1]),
            ],
            None,
            &mut |map| {
                map.texture(
                    &tex,
                    [origin[0], origin[1], MAP_PX, MAP_PX],
                    GuiBlitRegion::new([0.0, 0.0], src, src),
                    0xFFFF_FFFF,
                )
            },
        )?;
        // The player: an arrow at the middle, always pointing up.
        arrow(canvas, centre)?;
        if !prefs.show_names {
            labels.clear();
        }
        for label in &labels {
            let at = [centre[0] + label.1[0] + 5.0, centre[1] + label.1[1] - 4.0];
            let text = Text::literal(label.2.clone());
            let _ = canvas.text(&text, at, 0xFFFF_FFFF, true);
        }
        canvas.scope(&[PoseOp::Translate(centre[0], centre[1])], None, &mut |d| {
            for dot in &dots {
                d.fill(
                    [
                        dot.at[0] - DOT,
                        dot.at[1] - DOT,
                        DOT * 2.0,
                        DOT * 2.0,
                    ],
                    dot.argb,
                )?;
            }
            Ok(())
        })?;
        north(canvas, centre, radius, rot)?;
        Ok(())
    });

    let label = slice_label(core, prefs);
    let at = [origin[0] + 2.0, origin[1] + MAP_PX - 10.0];
    let _ = event.draw.draw_gui(&mut |canvas| {
        canvas.text(&label, at, 0xFFE6_E6E6, true)
    });
}

/// The dark disc and its rim, as a fan of triangles about the centre.
fn disc(canvas: &mut dyn GuiCanvas, centre: [f32; 2], radius: f32) -> Result<(), GuiDrawError> {
    canvas.triangles(&fan(centre, radius, BACKING))?;
    let inner = radius - 1.0;
    canvas.triangles(&ring(centre, inner, radius, RING))
}

/// A filled disc as a triangle fan.
fn fan(centre: [f32; 2], radius: f32, argb: u32) -> Vec<[GuiVertex; 3]> {
    const SEGMENTS: usize = 24;
    let mut out = Vec::with_capacity(SEGMENTS);
    let centre_vertex = GuiVertex {
        pos: centre,
        argb,
    };
    for i in 0..SEGMENTS {
        let a = std::f32::consts::TAU * i as f32 / SEGMENTS as f32;
        let b = std::f32::consts::TAU * (i + 1) as f32 / SEGMENTS as f32;
        out.push([
            centre_vertex,
            GuiVertex {
                pos: [centre[0] + radius * a.cos(), centre[1] + radius * a.sin()],
                argb,
            },
            GuiVertex {
                pos: [centre[0] + radius * b.cos(), centre[1] + radius * b.sin()],
                argb,
            },
        ]);
    }
    out
}

/// A one-pixel ring as quads split into triangle pairs.
fn ring(centre: [f32; 2], inner: f32, outer: f32, argb: u32) -> Vec<[GuiVertex; 3]> {
    const SEGMENTS: usize = 24;
    let mut out = Vec::with_capacity(SEGMENTS * 2);
    for i in 0..SEGMENTS {
        let a = std::f32::consts::TAU * i as f32 / SEGMENTS as f32;
        let b = std::f32::consts::TAU * (i + 1) as f32 / SEGMENTS as f32;
        let (sa, ca) = a.sin_cos();
        let (sb, cb) = b.sin_cos();
        let inner_a = GuiVertex {
            pos: [centre[0] + inner * ca, centre[1] + inner * sa],
            argb,
        };
        let inner_b = GuiVertex {
            pos: [centre[0] + inner * cb, centre[1] + inner * sb],
            argb,
        };
        let outer_a = GuiVertex {
            pos: [centre[0] + outer * ca, centre[1] + outer * sa],
            argb,
        };
        let outer_b = GuiVertex {
            pos: [centre[0] + outer * cb, centre[1] + outer * sb],
            argb,
        };
        out.push([inner_a, outer_a, outer_b]);
        out.push([inner_a, outer_b, inner_b]);
    }
    out
}

/// Where a column outside the sampled window sits on the rim, so a far waypoint still points
/// the right way. Relative to the disc centre.
fn rim(centre: [i32; 2], rot: f32, radius: f32, world: [f64; 3]) -> [f32; 2] {
    let dx = (world[0] - f64::from(centre[0])) as f32;
    let dz = (world[2] - f64::from(centre[1])) as f32;
    let len = (dx * dx + dz * dz).sqrt().max(0.001);
    let [x, z] = map_core::rotate(dx / len, dz / len, rot);
    let reach = radius - 3.0;
    [x * reach, z * reach]
}

/// The player arrow, drawn pointing up at the disc centre.
fn arrow(canvas: &mut dyn GuiCanvas, centre: [f32; 2]) -> Result<(), GuiDrawError> {
    let outline = 0xF0_10_10_14;
    let body = 0xFF_FF_FF_FF;
    let big = [
        GuiVertex {
            pos: [centre[0], centre[1] - 6.5],
            argb: outline,
        },
        GuiVertex {
            pos: [centre[0] - 5.0, centre[1] + 5.0],
            argb: outline,
        },
        GuiVertex {
            pos: [centre[0] + 5.0, centre[1] + 5.0],
            argb: outline,
        },
    ];
    let small = [
        GuiVertex {
            pos: [centre[0], centre[1] - 5.0],
            argb: body,
        },
        GuiVertex {
            pos: [centre[0] - 3.6, centre[1] + 4.0],
            argb: body,
        },
        GuiVertex {
            pos: [centre[0] + 3.6, centre[1] + 4.0],
            argb: body,
        },
    ];
    canvas.triangles(&[big, small])
}

/// The compass letter: where north ends up after the map turns.
fn north(
    canvas: &mut dyn GuiCanvas,
    centre: [f32; 2],
    radius: f32,
    rot: f32,
) -> Result<(), GuiDrawError> {
    // North is -Z in the world; `rotate` turns it into screen space, y growing downwards.
    let [x, z] = map_core::rotate(0.0, -1.0, rot);
    let reach = radius - 7.0;
    let at = [centre[0] + x * reach - 3.0, centre[1] + z * reach - 4.0];
    canvas.text(&Text::literal("N"), at, 0xFFFF_D966, true)
}

/// The strip at the bottom of the disc: which slice is drawn.
fn slice_label(core: &crate::Core, prefs: MapPrefs) -> Text {
    match core.preset {
        Some(y) => text::tr1("hud.slice_pinned", "Y %s", text::s(y)),
        None if prefs.cave_mode => text::tr0("hud.slice_feet", "Feet"),
        None => text::tr0("hud.slice_surface", "Surface"),
    }
}

/// Distance in metres, short enough to sit beside a waypoint's name.
fn distance_text(blocks: f64) -> String {
    if blocks < 10.0 {
        format!("{blocks:.1}m")
    } else {
        format!("{}m", blocks.round() as i64)
    }
}

/// The opt-in radar: players and mobs inside the drawn circle, and nothing else.
#[allow(clippy::too_many_arguments)]
fn radar(
    host: &dyn ClientHost,
    centre: [i32; 2],
    side: u32,
    blocks_radius: f64,
    rot: f32,
    px_per_block: f32,
    player_pos: [f64; 3],
    dots: &mut Vec<Dot>,
) {
    let Some(level) = host.level(host.dimension()) else {
        return;
    };
    // Never past the drawn disc, and never past the fairness limit, whatever the map size.
    let reach = blocks_radius.min(RADAR_BLOCKS);
    let min = [player_pos[0] - reach, player_pos[1] - 24.0, player_pos[2] - reach];
    let max = [player_pos[0] + reach, player_pos[1] + 24.0, player_pos[2] + reach];
    let own = host
        .local_player()
        .map_or(u32::MAX, |player| player.entity().id());
    let mut taken = 0usize;
    let _ = level.visit_entities_in(host, min, max, &mut |entity| {
        if entity.id() == own || taken >= MAX_DOTS {
            return ControlFlow::Continue(());
        }
        let Some(position) = entity.position(host) else {
            return ControlFlow::Continue(());
        };
        let dx = position[0] - player_pos[0];
        let dz = position[2] - player_pos[2];
        if dx * dx + dz * dz > reach * reach {
            return ControlFlow::Continue(());
        }
        // Invisibility is a server-side flag a client cannot read, so a sneaking mob still
        // shows; a dead one does not. `EntityRef` carries its own reads: `is_alive` and `kind`
        // take the host as an argument, and the type key answers its own id and category.
        if entity.is_alive(host) == Some(false) {
            return ControlFlow::Continue(());
        }
        let Some(kind) = entity.kind(host) else {
            return ControlFlow::Continue(());
        };
        let name = kind.id(host).map_or_else(String::new, |id| id.as_str().to_string());
        let Some(argb) = radar_colour(kind.category(host), &name) else {
            return ControlFlow::Continue(());
        };
        let at = map_core::screen_point(
            centre,
            side,
            px_per_block,
            rot,
            [position[0], position[1], position[2]],
        );
        if let Some(at) = at {
            dots.push(Dot { at, argb });
            taken += 1;
        }
        ControlFlow::Continue(())
    });
}

/// A dot colour per entity class; `None` leaves the entity off the radar.
fn radar_colour(category: Option<MobCategory>, kind: &str) -> Option<u32> {
    if kind == "minecraft:player" {
        return Some(0xFF_5A_A9_FF);
    }
    match category {
        Some(MobCategory::Monster) => Some(0xFF_E8_5C_5C),
        Some(
            MobCategory::Creature
            | MobCategory::Ambient
            | MobCategory::Axolotls
            | MobCategory::WaterCreature
            | MobCategory::WaterAmbient
            | MobCategory::UndergroundWaterCreature,
        ) => Some(0xFF_6F_CF_6F),
        _ => {
            // Villagers and golems are `misc` to vanilla but matter to a player; nothing else
            // that is misc (items, arrows, paintings, boats) earns a dot.
            let friendly = [
                "minecraft:villager",
                "minecraft:wandering_trader",
                "minecraft:iron_golem",
                "minecraft:snow_golem",
                "minecraft:allay",
            ];
            friendly.contains(&kind).then_some(0xFF_F2_C2_5C)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_far_waypoint_clamps_to_the_rim() {
        let [x, z] = rim([0, 0], 0.0, 40.0, [0.0, 64.0, 500.0]);
        assert!(z > 30.0, "the dot stays on the rim: {z}");
        assert!(x.abs() < 0.001);
    }

    #[test]
    fn radar_colours_skip_clutter() {
        assert_eq!(radar_colour(Some(MobCategory::Monster), "minecraft:zombie"), Some(0xFF_E8_5C_5C));
        assert_eq!(radar_colour(None, "minecraft:player"), Some(0xFF_5A_A9_FF));
        assert_eq!(radar_colour(Some(MobCategory::Misc), "minecraft:item"), None);
        assert_eq!(
            radar_colour(Some(MobCategory::Misc), "minecraft:villager"),
            Some(0xFF_F2_C2_5C)
        );
    }

    #[test]
    fn the_disc_fan_covers_the_circle() {
        let fan = fan([10.0, 10.0], 20.0, 0xFFFF_FFFF);
        assert!(!fan.is_empty());
        for triangle in &fan {
            for vertex in triangle {
                let dx = vertex.pos[0] - 10.0;
                let dy = vertex.pos[1] - 10.0;
                assert!(dx * dx + dy * dy <= 20.0 * 20.0 + 0.01);
            }
        }
    }
}

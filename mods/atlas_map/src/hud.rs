//! The map on screen: a framed disc, the round texture turned with the player, letters round the
//! edge, waypoint markers with distance labels, the opt-in radar, and the three buttons that make
//! the disc usable on a phone.
//!
//! The buttons are why this file owns any input at all. A HUD drawn in `render_gui_post` sits over
//! the world, so nothing there can receive a click; `mouse_button_post` gives the pointer's own
//! event, and `host.cursor()` says where it was. The buttons are hit-tested in that order, against
//! the exact rectangles drawn a moment earlier.

use std::ops::ControlFlow;

use mod_api::client::hud_layout::PoseOp;
use mod_api::{
    ClientHost, GuiBlitRegion, GuiCanvas, GuiDrawError, GuiVertex, MobCategory, RenderGuiPostEvent,
    Text,
};

use crate::map_core::{self, MAP_PX, RADAR_BLOCKS};
use crate::sampler::SIDE;
use crate::text;

/// Gap between the disc and the screen edge, in GUI pixels.
const MARGIN: f32 = 6.0;
/// Half-side of a waypoint or radar dot, in GUI pixels.
const DOT: f32 = 1.6;
/// Most radar dots drawn in one frame, so a crowded village never costs a frame.
const MAX_DOTS: usize = 24;
/// Waypoint labels drawn at once: the nearest few, so the disc stays readable on a phone.
const MAX_LABELS: usize = 2;
/// Gap between the disc and its button row.
const BUTTON_GAP: f32 = 3.0;
/// Height of one button, in GUI pixels: a real touch target on a phone.
const BUTTON_H: f32 = 16.0;
/// How many buttons the row holds.
pub const BUTTONS: usize = 3;

/// The shared Sunrise dark card, the same tones the settings pages use.
const CARD: u32 = 0xF2_0F_11_18;
const CARD_RIM: u32 = 0x14_FF_FF_FF;
/// Sunrise orange, the accent every card uses.
const ACCENT: u32 = 0xFF_F9_80_1D;
/// The disc's own dark backing, behind the texture.
const BACKING: u32 = 0xFF_14_17_1F;
/// The ring just outside the texture.
const RING: u32 = 0xFF_2C_31_3D;
/// A button at rest and under the finger.
const BUTTON: u32 = 0xFF_23_27_31;
const BUTTON_HOT: u32 = 0xFF_33_39_45;
const BUTTON_TEXT: u32 = 0xFF_E8_EA_EE;

/// One dot: where it sits relative to the disc centre, and its colour.
#[derive(Clone, Copy)]
struct Dot {
    at: [f32; 2],
    argb: u32,
}

/// Where one button sits on screen, in GUI pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ButtonRect {
    pub rect: [f32; 4],
}

/// The whole HUD's geometry for one frame, so the drawing and the hit test agree exactly.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Frame {
    /// The whole card's rectangle.
    pub card: [f32; 4],
    /// The disc's centre.
    pub centre: [f32; 2],
    /// The disc's radius.
    pub radius: f32,
    /// The disc's own rectangle, where the texture is drawn.
    pub disc: [f32; 4],
    /// The three buttons, left to right.
    pub buttons: [ButtonRect; BUTTONS],
}

impl Frame {
    /// Lay the card out for a GUI `size` and a corner, or `None` when the screen is too small to
    /// hold the disc and its buttons at all.
    pub fn new(size: [f32; 2], corner: u32) -> Option<Self> {
        let row_h = BUTTON_GAP + BUTTON_H;
        let card_w = MAP_PX + MARGIN;
        let card_h = MAP_PX + MARGIN + row_h;
        if size[0] < card_w + MARGIN || size[1] < card_h + MARGIN {
            return None;
        }
        let left = match corner {
            0 | 2 => MARGIN,
            _ => size[0] - card_w - MARGIN,
        };
        let top = match corner {
            0 | 1 => MARGIN,
            _ => size[1] - card_h - MARGIN,
        };
        let card = [left, top, card_w, card_h];
        let disc = [left + MARGIN / 2.0, top + MARGIN / 2.0, MAP_PX, MAP_PX];
        let centre = [disc[0] + MAP_PX / 2.0, disc[1] + MAP_PX / 2.0];
        let buttons_top = disc[1] + MAP_PX + BUTTON_GAP;
        let button_w = (MAP_PX - BUTTON_GAP * (BUTTONS as f32 - 1.0)) / BUTTONS as f32;
        let mut buttons = [ButtonRect {
            rect: [0.0; 4],
        }; BUTTONS];
        for (index, slot) in buttons.iter_mut().enumerate() {
            *slot = ButtonRect {
                rect: [
                    disc[0] + index as f32 * (button_w + BUTTON_GAP),
                    buttons_top,
                    button_w,
                    BUTTON_H,
                ],
            };
        }
        Some(Self {
            card,
            centre,
            radius: MAP_PX / 2.0,
            disc,
            buttons,
        })
    }

    /// The button under a GUI point, if any.
    pub fn button_at(&self, cursor: [f32; 2]) -> Option<usize> {
        self.buttons.iter().position(|button| {
            let [x, y, w, h] = button.rect;
            cursor[0] >= x && cursor[0] <= x + w && cursor[1] >= y && cursor[1] <= y + h
        })
    }
}

/// Draw this frame's map, answering the geometry it used so a touch can hit it.
///
/// `None` when there is nothing to draw yet, so no press can land on an invisible button.
pub fn draw(
    host: &dyn ClientHost,
    event: &mut RenderGuiPostEvent<'_>,
    core: &crate::Core,
    prefs: crate::map_core::MapPrefs,
) -> Option<Frame> {
    let shown = core.painter.shown()?;
    let player = host.local_player()?;
    let entity = player.entity();
    let pos = entity.position(host)?;
    let yaw = entity.rotation(host).map_or(0.0, |rotation| rotation[0]);
    let frame = Frame::new(event.draw.size(), prefs.corner)?;
    let side = shown.side.max(1);
    let px_per_block = MAP_PX / side as f32;
    let rot = map_core::heading_rotation(yaw);

    // Waypoint markers and their labels: distance, spot, text.
    let mut labels: Vec<(f32, [f32; 2], String)> = Vec::new();
    let mut dots: Vec<Dot> = Vec::new();
    for wp in core.book.list(&core.dimension) {
        let world = [
            f64::from(wp.x) + 0.5,
            f64::from(wp.y),
            f64::from(wp.z) + 0.5,
        ];
        let on_map = map_core::screen_point(shown.centre, side, px_per_block, rot, world);
        // A marker off the disc still points the right way from the rim.
        let at = on_map.unwrap_or_else(|| rim(shown.centre, rot, frame.radius, world));
        let alpha = if on_map.is_some() { 0xFF } else { 0x99 };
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
    if !prefs.show_names {
        labels.clear();
    }
    labels.truncate(MAX_LABELS);

    if prefs.radar {
        radar(host, shown.centre, side, rot, px_per_block, pos, &mut dots);
    }

    let hot = frame.button_at(host.cursor());
    let buttons = [Text::literal("HUD"), Text::literal("−"), Text::literal("+")];
    let tex = crate::sampler::texture_id();
    let src = [SIDE as i32, SIDE as i32];
    // The whole HUD is one drawing group: a refusal drops it all rather than half of it.
    let _ = event.draw.draw_gui(&mut |canvas| {
        card(canvas, frame)?;
        disc(canvas, &frame)?;
        canvas.scope(
            &[
                PoseOp::Translate(frame.centre[0], frame.centre[1]),
                PoseOp::Rotate(rot),
                PoseOp::Translate(-frame.centre[0], -frame.centre[1]),
            ],
            None,
            &mut |map| {
                map.texture(
                    &tex,
                    frame.disc,
                    GuiBlitRegion::new([0.0, 0.0], src, src),
                    0xFFFF_FFFF,
                )
            },
        )?;
        // Markers ride the disc, so they turn with it.
        canvas.scope(
            &[
                PoseOp::Translate(frame.centre[0], frame.centre[1]),
                PoseOp::Rotate(rot),
                PoseOp::Translate(-frame.centre[0], -frame.centre[1]),
            ],
            None,
            &mut |markers| {
                for dot in &dots {
                    markers.fill(
                        [
                            frame.centre[0] + dot.at[0] - DOT,
                            frame.centre[1] + dot.at[1] - DOT,
                            DOT * 2.0,
                            DOT * 2.0,
                        ],
                        dot.argb,
                    )?;
                }
                Ok(())
            },
        )?;
        // Labels and the player arrow stay upright, whatever the disc does. A label is clipped
        // to the disc's own width instead of measured, so it can never run across the card.
        let half = MAP_PX / 2.0 - 6.0;
        for (_, at, line) in &labels {
            let x = (frame.centre[0] + at[0] + 4.0).clamp(frame.centre[0] - half, frame.centre[0] + half);
            let y = (frame.centre[1] + at[1] - 4.0)
                .clamp(frame.centre[1] - frame.radius + 4.0, frame.centre[1] + half);
            let text = Text::literal(line.clone());
            let _ = canvas.text(&text, [x, y], 0xFFE6_E9_EE, true);
        }
        arrow(canvas, frame.centre)?;
        letters(canvas, frame, rot)?;
        for (index, slot) in frame.buttons.iter().enumerate() {
            let fill = if hot == Some(index) { BUTTON_HOT } else { BUTTON };
            canvas.fill(slot.rect, fill)?;
            // The glyph is centred on a fixed 5-pixel cell: the canvas kit cannot measure text.
            let at = [
                slot.rect[0] + (slot.rect[2] - 5.0) / 2.0,
                slot.rect[1] + (slot.rect[3] - 8.0) / 2.0,
            ];
            let _ = canvas.text(&buttons[index], at, BUTTON_TEXT, false);
        }
        let slice = slice_label(core, prefs);
        canvas.text(&slice, [frame.disc[0] + 3.0, frame.disc[1] + MAP_PX - 10.0], 0xFFCC_D0_D8, true)
    });
    Some(frame)
}

/// The card behind the disc and its buttons: a rounded dark panel with a one-pixel light rim and
/// an accent edge along the top.
fn card(canvas: &mut dyn GuiCanvas, frame: Frame) -> Result<(), GuiDrawError> {
    let [x, y, w, h] = frame.card;
    // A soft drop shadow, one pixel out on three sides.
    canvas.fill([x + 1.0, y + 2.0, w, h], 0x55_00_00_00)?;
    canvas.fill(frame.card, CARD)?;
    canvas.fill([x, y, w, 1.0], ACCENT)?;
    canvas.fill([x, y + h - 1.0, w, 1.0], CARD_RIM)
}

/// The dark disc and its rim, as a fan of triangles about the centre.
fn disc(canvas: &mut dyn GuiCanvas, frame: &Frame) -> Result<(), GuiDrawError> {
    canvas.triangles(&fan(frame.centre, frame.radius + 1.5, RING))?;
    canvas.triangles(&fan(frame.centre, frame.radius, BACKING))
}

/// A filled disc as a triangle fan; 40 segments keeps the rim smooth on a phone.
fn fan(centre: [f32; 2], radius: f32, argb: u32) -> Vec<[GuiVertex; 3]> {
    const SEGMENTS: usize = 40;
    let mut out = Vec::with_capacity(SEGMENTS);
    let hub = GuiVertex {
        pos: centre,
        argb,
    };
    for step in 0..SEGMENTS {
        let a = std::f32::consts::TAU * step as f32 / SEGMENTS as f32;
        let b = std::f32::consts::TAU * (step + 1) as f32 / SEGMENTS as f32;
        out.push([
            hub,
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

/// Where a column outside the sampled window sits on the rim, so a far waypoint still points the
/// right way. Relative to the disc centre.
fn rim(centre: [i32; 2], rot: f32, radius: f32, world: [f64; 3]) -> [f32; 2] {
    let dx = (world[0] - f64::from(centre[0])) as f32;
    let dz = (world[2] - f64::from(centre[1])) as f32;
    let len = (dx * dx + dz * dz).sqrt().max(0.001);
    let [x, z] = map_core::rotate(dx / len, dz / len, rot);
    let reach = radius - 4.0;
    [x * reach, z * reach]
}

/// The player arrow, drawn pointing up at the disc centre.
fn arrow(canvas: &mut dyn GuiCanvas, centre: [f32; 2]) -> Result<(), GuiDrawError> {
    let outline = 0xF0_0A_0C_11;
    let body = 0xFF_FF_FF_FF;
    let big = [
        GuiVertex {
            pos: [centre[0], centre[1] - 7.0],
            argb: outline,
        },
        GuiVertex {
            pos: [centre[0] - 5.4, centre[1] + 5.4],
            argb: outline,
        },
        GuiVertex {
            pos: [centre[0] + 5.4, centre[1] + 5.4],
            argb: outline,
        },
    ];
    let small = [
        GuiVertex {
            pos: [centre[0], centre[1] - 5.2],
            argb: body,
        },
        GuiVertex {
            pos: [centre[0] - 3.8, centre[1] + 4.2],
            argb: body,
        },
        GuiVertex {
            pos: [centre[0] + 3.8, centre[1] + 4.2],
            argb: body,
        },
    ];
    canvas.triangles(&[big, small])
}

/// The four compass letters, placed where each direction ends up after the disc turns. The letter
/// nearest the top is drawn in the accent, so north is findable at a glance.
fn letters(canvas: &mut dyn GuiCanvas, frame: Frame, rot: f32) -> Result<(), GuiDrawError> {
    // North is -Z in the world; `rotate` turns it into screen space, y growing downwards.
    let dirs = [
        ("N", 0.0f32, -1.0f32),
        ("E", 1.0, 0.0),
        ("S", 0.0, 1.0),
        ("W", -1.0, 0.0),
    ];
    let mut top_letter = 0usize;
    let mut top_y = f32::MAX;
    for (index, (_, dx, dz)) in dirs.iter().enumerate() {
        let [_, y] = map_core::rotate(*dx, *dz, rot);
        if y < top_y {
            top_y = y;
            top_letter = index;
        }
    }
    for (index, (label, dx, dz)) in dirs.iter().enumerate() {
        let [x, y] = map_core::rotate(*dx, *dz, rot);
        let reach = frame.radius - 8.0;
        let colour = if index == top_letter {
            ACCENT
        } else {
            0xCC_D6_DA_E2
        };
        let at = [
            frame.centre[0] + x * reach - 2.5,
            frame.centre[1] + y * reach - 4.0,
        ];
        canvas.text(&Text::literal(*label), at, colour, true)?;
    }
    Ok(())
}

/// The strip at the bottom of the disc: which slice is drawn.
fn slice_label(core: &crate::Core, prefs: crate::map_core::MapPrefs) -> Text {
    match (core.preset, prefs.cave_mode) {
        (Some(y), _) => text::tr1("hud.slice_pinned", "Y %s", text::s(y)),
        (None, true) => text::tr0("hud.slice_feet", "Feet"),
        (None, false) => text::tr0("hud.slice_surface", "Surface"),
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
fn radar(
    host: &dyn ClientHost,
    centre: [i32; 2],
    side: u32,
    rot: f32,
    px_per_block: f32,
    player_pos: [f64; 3],
    dots: &mut Vec<Dot>,
) {
    let Some(level) = host.level(host.dimension()) else {
        return;
    };
    // Never past the drawn disc, and never past the fairness limit, whatever the zoom.
    let drawn = f64::from(side) / 2.0;
    let reach = drawn.min(RADAR_BLOCKS);
    let min = [
        player_pos[0] - reach,
        player_pos[1] - 24.0,
        player_pos[2] - reach,
    ];
    let max = [
        player_pos[0] + reach,
        player_pos[1] + 24.0,
        player_pos[2] + reach,
    ];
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
        // A dead creature is left out; invisibility is a server-side flag a client cannot read.
        if entity.is_alive(host) == Some(false) {
            return ControlFlow::Continue(());
        }
        let Some(kind) = entity.kind(host) else {
            return ControlFlow::Continue(());
        };
        let name = kind
            .id(host)
            .map_or_else(String::new, |id| id.as_str().to_string());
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
            // Villagers and golems are `misc` to vanilla but matter to a player.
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
        assert_eq!(
            radar_colour(Some(MobCategory::Monster), "minecraft:zombie"),
            Some(0xFF_E8_5C_5C)
        );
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
        assert_eq!(fan.len(), 40);
        for triangle in &fan {
            for vertex in triangle {
                let dx = vertex.pos[0] - 10.0;
                let dy = vertex.pos[1] - 10.0;
                assert!(dx * dx + dy * dy <= 20.0 * 20.0 + 0.01);
            }
        }
    }

    #[test]
    fn every_corner_puts_the_card_on_screen() {
        for corner in 0..4 {
            let frame = Frame::new([320.0, 240.0], corner).expect("a 320x240 phone holds it");
            let [x, y, w, h] = frame.card;
            assert!(x >= 0.0 && y >= 0.0, "corner {corner} at {x},{y}");
            assert!(x + w <= 320.0 && y + h <= 240.0, "corner {corner} runs off");
        }
    }

    #[test]
    fn a_tiny_screen_draws_no_hud_rather_than_half_of_one() {
        assert!(Frame::new([100.0, 80.0], 1).is_none());
    }

    #[test]
    fn the_buttons_sit_under_the_disc_inside_the_card() {
        let frame = Frame::new([854.0, 480.0], 3).unwrap();
        for button in frame.buttons {
            let [x, y, w, h] = button.rect;
            assert!(x >= frame.card[0] && x + w <= frame.card[0] + frame.card[2] + 0.01);
            assert!(y >= frame.card[1] && y + h <= frame.card[1] + frame.card[3] + 0.01);
            assert!(h >= 16.0, "a real touch target: {h}");
        }
        // The row is three buttons across, with no overlap.
        assert!(frame.buttons[0].rect[0] + frame.buttons[0].rect[2] < frame.buttons[1].rect[0]);
        assert!(frame.buttons[1].rect[0] + frame.buttons[1].rect[2] < frame.buttons[2].rect[0]);
    }

    #[test]
    fn a_touch_on_a_button_hits_exactly_that_button() {
        let frame = Frame::new([854.0, 480.0], 0).unwrap();
        for (index, button) in frame.buttons.iter().enumerate() {
            let [x, y, w, h] = button.rect;
            let middle = [x + w / 2.0, y + h / 2.0];
            assert_eq!(frame.button_at(middle), Some(index));
            // A point just outside falls through to nothing.
            assert_eq!(frame.button_at([x - 2.0, y + h / 2.0]), None);
        }
        // The disc itself is not a button.
        assert_eq!(frame.button_at(frame.centre), None);
    }

    #[test]
    fn distance_reads_short_then_round() {
        assert_eq!(distance_text(4.25), "4.2m");
        assert_eq!(distance_text(63.6), "64m");
    }
}

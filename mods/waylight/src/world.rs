//! Tick-selected world presentation. Render reads a bounded snapshot without sorting or raycasts.
use std::{sync::OnceLock, time::Instant};
use mod_api::{ClientHost, ClipBlock, ClipFluid, ClipOutcome, CollisionContext, HudMode, NameTagOptions, RenderGuiPostEvent, SubmitCustomGeometryEvent, Text, WorldDepth, WorldLine, WorldQuad};
use crate::{State, core::{self, Fade, Mark, Roster}, distance_text, icons, mark_name, trail, tr};

#[derive(Default)]
pub struct World {
    roster: Roster,
    dimension: String,
    tick: Option<Instant>,
    entries: Vec<Entry>,
}
struct Entry { mark: Mark, alpha: Fade, beam: Fade }

impl World {
    pub fn tick(&mut self, host: &dyn ClientHost, state: &State, eye: [f64;3]) {
        let dim = host.dimension();
        if self.dimension != dim { *self = Self::default(); self.dimension = dim.into(); }
        self.tick = Some(Instant::now());
        self.roster.update(&state.marks, dim, eye, state.tracked, state.cap, state.tracked_only);
        for &id in &self.roster.ids {
            if let Some(mark) = state.marks.iter().find(|m| m.id == id)
                && !self.entries.iter().any(|e| e.mark.id == id)
            { self.entries.push(Entry { mark: mark.clone(), alpha: Fade::default(), beam: Fade::default() }); }
        }
        let mut rays = 0;
        let level = if state.beams { host.level(dim) } else { None };
        for e in &mut self.entries {
            let wanted = self.roster.ids.contains(&e.mark.id);
            if wanted && let Some(mark) = state.marks.iter().find(|m| m.id == e.mark.id) && *mark != e.mark { e.mark.clone_from(mark); }
            let a = e.mark.anchor();
            let d = core::distance(eye,a);
            let beam = wanted && rays < 3 && core::show_beam(d,state.beams,true) && level.as_ref().is_some_and(|l| {
                rays += 1;
                matches!(l.clip(host,eye,[a[0],a[1]+1.25,a[2]],ClipBlock::Visual,ClipFluid::None,CollisionContext::Empty), Ok(ClipOutcome::Miss))
            });
            e.alpha.update(wanted,state.reduce);
            e.beam.update(beam,state.reduce);
        }
        self.entries.retain(|e| !e.alpha.gone());
        // Rapid teleports can displace multiple entire rosters before six ticks elapse.
        while self.entries.len() > state.cap + 8 {
            let Some(i) = self.entries.iter().position(|e| !self.roster.ids.contains(&e.mark.id)) else { break };
            self.entries.remove(i);
        }
    }

    pub fn render(&self, state: &State, host: &dyn ClientHost, ev: &mut SubmitCustomGeometryEvent<'_>) {
        if state.muted || self.dimension != host.dimension() { return; }
        let camera = ev.view.camera_position();
        let forward = ev.view.camera_forward();
        let dimensions = host.window_size().zip(host.gui_scale()).map(|(px,scale)| px.map(|v| v.div_ceil(scale.max(1)) as f32));
        let up = ev.view.camera_up().map(f64::from);
        let left = ev.view.camera_left().map(f64::from);
        let fraction = self.tick.map_or(1.0, |at| at.elapsed().as_secs_f32()*20.0).min(1.0);
        let aimed = self.entries.iter().filter(|e| self.roster.ids.contains(&e.mark.id)).filter_map(|e| {
            let anchor = e.mark.anchor();
            let score = core::aim_score(camera,forward,core::icon_anchor(camera,anchor));
            (score >= core::aim_threshold(core::distance(camera,anchor))).then_some((e.mark.id,score))
        }).max_by(|a,b| a.1.total_cmp(&b.1)).map(|(id,_)| id);
        let mut beam_count = 0;
        for e in &self.entries {
            let alpha = e.alpha.sample(fraction);
            if alpha <= 0.025 { continue; }
            let m = &e.mark;
            let anchor = m.anchor();
            let d = core::distance(camera,anchor);
            if !d.is_finite() { continue; }
            let track = state.tracked == Some(m.id);
            let rgb = crate::mark_rgb(m);
            let beam = e.beam.sample(fraction)*core::beam_strength(d,(camera[0]-anchor[0]).hypot(camera[2]-anchor[2]),forward[1]);
            if beam > 0.015 && beam_count < 3 {
                draw_beacon(ev,anchor,rgb,alpha*beam,state.reduce);
                beam_count += 1;
            }
            let at = core::icon_anchor(camera,anchor);
            let center = [at[0],at[1]+0.5,at[2]];
            let centred = host.project(center).zip(dimensions).is_some_and(|(p,size)|
                (p[0]*size[0]*0.5).hypot(p[1]*size[1]*0.5) <= 12.0);
            let pulse = if track && !state.reduce { 1.0+0.035*((host.gui_ticks() as f32+fraction)*0.12).sin() } else { 1.0 };
            let (radius, near_alpha)=trail::world_pose(d);
            let unit = radius*f64::from(state.marker_scale*pulse*if track {1.12} else {1.0});
            let index = crate::mark_icon(m);
            let icon_alpha = alpha * near_alpha * (1.0-0.30*beam) * if centred {0.60} else {1.0};
            if icon_alpha >= 0.025 {
                draw_stamp(ev,index,&Stamp { center, up, left, unit, rgb, alpha: icon_alpha });
            }
            if alpha*near_alpha > 0.6 && (aimed == Some(m.id) || (track && state.always_track)) {
                let label = if track || state.aim_distance { tr("name_distance","%s · %s",vec![mark_name(m),distance_text(d)]) } else { mark_name(m) };
                let mut label = label;
                if track { label.style.color = Some("#c1cbd8".into()); }
                let p = std::array::from_fn(|i| at[i]-up[i]*unit*13.0);
                let options = NameTagOptions::new(true,false,255).with_scale(unit as f32*0.83).with_faded_alpha(215);
                let mut shadow=label.clone(); shadow.style.color=Some("#070a18".into());
                let q=std::array::from_fn(|i|p[i]-(up[i]+left[i])*unit*0.72);
                let _=ev.draw.name_tag(q,&shadow,options);
                let _ = ev.draw.name_tag(p,&label,options);
            }
        }
    }
}

struct Stamp { center: [f64;3], up: [f64;3], left: [f64;3], unit: f64, rgb: u32, alpha: f32 }
fn draw_stamp(ev: &mut SubmitCustomGeometryEvent<'_>, index: usize, p: &Stamp) {
    static TILES: OnceLock<[Vec<icons::Tile>;icons::COUNT]> = OnceLock::new();
    let tiles = &TILES.get_or_init(|| std::array::from_fn(icons::tiles))[index];
    let vertex = |x: u8,y: u8| std::array::from_fn(|i| p.center[i]+p.unit*((8.0-f64::from(x))*p.left[i]+(8.0-f64::from(y))*p.up[i]));
    let mut quads = [WorldQuad::new([[0.0;3];4],0,WorldDepth::ThroughWalls);256];
    for (q,t) in quads.iter_mut().zip(tiles) {
        let [r,g,b,_] = t.rgb.map(u32::from);
        let color = ((r*((p.rgb>>16)&255)/255)<<16) | ((g*((p.rgb>>8)&255)/255)<<8) | (b*(p.rgb&255)/255);
        *q = WorldQuad::new([vertex(t.x,t.y),vertex(t.x,t.y+t.h),vertex(t.x+t.w,t.y+t.h),vertex(t.x+t.w,t.y)],((p.alpha*255.0) as u32)<<24 | color,WorldDepth::ThroughWalls);
    }
    let _ = ev.draw.quads(&quads[..tiles.len()]);
}

fn draw_beacon(ev: &mut SubmitCustomGeometryEvent<'_>, [x,y,z]: [f64;3], rgb: u32, strength: f32, reduce: bool) {
    let mut quads = [WorldQuad::new([[0.0;3];4],0,WorldDepth::Tested);120];
    let mut count = 0;
    let diagonal = std::f64::consts::FRAC_1_SQRT_2;
    for (plane,(dx,dz)) in [(1.0,0.0),(0.0,1.0),(diagonal,diagonal),(diagonal,-diagonal)].into_iter().enumerate() {
        for (layer,(width,opacity)) in [(0.32,33.0),(0.145,62.0),(0.05,98.0)].into_iter().enumerate() {
            if (layer == 0 && reduce) || (layer == 2 && (plane >= 2 || reduce)) { continue; }
            for i in 0..12 {
                let bottom = 0.12+f64::from(i)*1.55;
                let top = bottom+1.55;
                let shape = 1.0-core::smoothstep((i as f32+0.5)/12.0);
                let wx = width*dx;
                let wz = width*dz;
                let color = ((opacity*shape*strength) as u32)<<24 | rgb;
                quads[count] = WorldQuad::new([[x-wx,y+top,z-wz],[x-wx,y+bottom,z-wz],[x+wx,y+bottom,z+wz],[x+wx,y+top,z+wz]],color,WorldDepth::Tested);
                count += 1;
            }
        }
    }
    let ring: [[f64;3];16] = std::array::from_fn(|i| {
        let a=i as f64*std::f64::consts::TAU/16.0;
        [x+0.72*a.cos(),y+0.045,z+0.72*a.sin()]
    });
    let ring_alpha = ((strength*175.0) as u32)<<24 | rgb;
    let lines: [WorldLine;16] = std::array::from_fn(|i| WorldLine::new(ring[i],ring[(i+1)%16],ring_alpha,1.2,WorldDepth::Tested));
    let _ = ev.draw.quads(&quads[..count]);
    let _ = ev.draw.lines(&lines);
}

pub fn edge_guidance(state: &State, host: &dyn ClientHost, ev: &mut RenderGuiPostEvent<'_>) {
    if state.muted || !matches!(host.hud_mode(),HudMode::AllVisible) || host.observed_screen_id().is_some() || host.mod_screen().is_some() { return; }
    let Some(mark) = state.marks.iter().find(|m| Some(m.id)==state.tracked && m.visible && m.dimension==host.dimension()) else { return };
    let Some(cam) = host.camera() else { return };
    let mut at=mark.anchor(); at[1]+=2.0;
    let d=core::distance(cam.position,at);
    if !d.is_finite() || d>8192.0 { return; }
    let size=ev.draw.size();
    let direction = if let Some([x,y,_])=host.project(at) {
        if x.abs()<=1.0 && y.abs()<=1.0 { return; }
        [x*size[0],-y*size[1]]
    } else {
        let delta: [f64;3]=std::array::from_fn(|i| at[i]-cam.position[i]);
        let dot=|row| (0..3).map(|i| delta[i]*f64::from(cam.view[i*4+row])).sum::<f64>() as f32;
        [dot(0),-dot(1)]
    };
    let Some([x,y])=core::edge_point(direction,size) else { return };
    let arrow=if direction[0].abs()+direction[1].abs()<0.0001 { "▼" }
        else if direction[0].abs()>direction[1].abs() { if direction[0]>0.0 { "▶" } else { "◀" } }
        else if direction[1]>0.0 { "▼" } else { "▲" };
    let label=Text::literal(arrow).append(Text::literal(" ")).append(distance_text(d));
    let width=host.text_width(&label) as f32;
    let left=(x-width*0.5).clamp(5.0,(size[0]-width-5.0).max(5.0));
    let _ = ev.draw.draw_gui(&mut |c| {
        c.fill([left-3.0,y-7.0,width+6.0,15.0],0xdd10141c)?;
        c.text(&label,[left,y-4.0],0xff000000|crate::mark_rgb(mark),true)
    });
}

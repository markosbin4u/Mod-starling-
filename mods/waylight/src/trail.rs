//! Lantern Trail palette, pure presentation policies, and bounded GUI painting.
use mod_api::{GuiCanvas, GuiDrawError, Text, client::hud_layout::{Blend,PoseOp}};
use crate::{core,icons, tr};
pub type Rect = [f32;4];
pub const PANEL: u32 = 0xff1a2447;
pub const PANEL_END: u32 = 0xff0e1429;
pub const RIM: u32 = 0xff3a4a86;
pub const DARK: u32 = 0xff070a18;
pub const ROW_TOP: u32 = 0xff1e2b55;
pub const ROW_END: u32 = 0xff151e40;
pub const SHADE: u32 = 0xe60e1530;
pub const WELL: u32 = 0xff0b1130;
pub const LIGHT: u32 = 0xffffffff;
pub const DIM: u32 = 0xffbfcbeb;
pub const GOLD: u32 = 0xfff2b24c;
pub const WARN: u32 = 0xffffd478;
pub const BAD: u32 = 0xffff6b78;
pub const INFO: u32 = 0xff74c0ff;
pub const WHITE_RGB: u32 = 0x00ffffff;
pub const OPAQUE: u32 = 0xff000000;
const LANTERNS: [&str;4] = ["waylight:trail_lantern_0","waylight:trail_lantern_1","waylight:trail_lantern_2","waylight:trail_lantern_3"];
const FLAMES: [&str;4] = ["waylight:trail_flame_0","waylight:trail_flame_1","waylight:trail_flame_2","waylight:trail_flame_3"];
const ARROWS: [&str;8] = ["waylight:trail_arrow_0","waylight:trail_arrow_1","waylight:trail_arrow_2","waylight:trail_arrow_3","waylight:trail_arrow_4","waylight:trail_arrow_5","waylight:trail_arrow_6","waylight:trail_arrow_7"];

pub fn alpha(color:u32, opacity:u8) -> u32 { (u32::from(opacity)<<24) | (color & WHITE_RGB) }
pub fn bearing(right:f64, ahead:f64) -> Option<usize> {
    if !right.is_finite() || !ahead.is_finite() || right.hypot(ahead)<0.01 { return None; }
    Some(((right.atan2(ahead)/std::f64::consts::FRAC_PI_4).round() as i32).rem_euclid(8) as usize)
}
pub fn world_bearing(x:f64,z:f64,yaw:f64)->Option<usize> {
    bearing(-x*yaw.cos()-z*yaw.sin(),-x*yaw.sin()+z*yaw.cos())
}
pub fn contains_folded(label:&str,needle:&str)->bool {
    needle.is_empty() || label.char_indices().any(|(i,_)| {
        let mut rest=label[i..].chars().flat_map(char::to_lowercase);
        needle.chars().all(|c|rest.next()==Some(c))
    })
}
pub fn intro(seconds:f32,reduce:bool)->f32 {
    if reduce {1.0}else{core::smoothstep(seconds/0.20)}
}
pub fn new_pulse(tick:i32,empty:bool,reduce:bool)->f32 {
    if empty && !reduce {0.93+0.07*(tick as f32*0.12).sin()}else{1.0}
}
pub fn glow(distance:Option<f64>, clock:f32, reduce:bool) -> u8 {
    match distance { Some(d) if d<60.0 => if reduce {178} else {(188.0+34.0*(clock*0.18).sin()) as u8}, Some(d) if d<400.0 => 112, _=>51 }
}
pub fn flicker(clock:f32, reduce:bool) -> usize { if reduce {0} else {((clock.max(0.0) as usize)/3)%4} }
pub fn pop(age:f32, reduce:bool) -> f32 { if reduce || !(0.0..6.0).contains(&age) {1.0} else {1.0+0.3*(age/6.0*std::f32::consts::PI).sin()} }
pub fn shake(age:f32, reduce:bool) -> f32 { if reduce || !(0.0..6.0).contains(&age) {0.0} else { ((1.0-age/6.0)*1.7*(age*2.8).sin()).round() } }
pub fn pager(count:usize, rows:usize) -> bool { count>rows }
pub fn scene(dim:&str) -> &'static str {
    match dim {
        "minecraft:overworld"|"overworld"=>"waylight:trail_scene_overworld",
        "minecraft:the_nether"|"the_nether"=>"waylight:trail_scene_nether",
        "minecraft:the_end"|"the_end"=>"waylight:trail_scene_end",
        _=>"waylight:trail_scene_neutral",
    }
}
pub fn art(c:&mut dyn GuiCanvas,id:&str,r:Rect,tint:u32) { let _=c.blit_sprite(id,r,None,tint,Blend::Textured); }
pub fn frame(c:&mut dyn GuiCanvas,[x,y,w,h]:Rect) -> Result<(),GuiDrawError> {
    c.fill([x,y,w,h],DARK)?;
    c.fill_gradient([x+1.0,y+1.0,w-2.0,h-2.0],PANEL,PANEL_END)?;
    c.fill([x+1.0,y+1.0,w-2.0,1.0],RIM)
}
pub fn header(c:&mut dyn GuiCanvas,[x,y,w,h]:Rect,tint:u32,clock:f32,reduce:bool,scenery:bool,(arrival,rtl):(f32,bool)) -> Result<(),GuiDrawError> {
    c.fill_gradient([x,y,w,h],PANEL,ROW_END)?;
    if scenery {
        c.scope(&[],Some([x,y,w,h]),&mut |c| {
        let shifted=y+((1.0-arrival)*2.0).round();
        art(c,"waylight:trail_header",[x,shifted,w,h],alpha(LIGHT,(arrival*255.0) as u8));
        art(c,"waylight:trail_path",[x,shifted,w,h],alpha(tint,(arrival*255.0) as u8));
        for (i,(fx,fy)) in [(0.17,0.23),(0.58,0.23),(0.72,0.50)].into_iter().enumerate() {
            let phase=if reduce {0.0} else {clock*0.045+i as f32};
            let xx=(x+w*fx+3.0*phase.sin()).round();let yy=(y+h*fy+2.0*phase.cos()).round();
            c.fill([xx,yy,1.0,1.0],alpha(WARN,if reduce {149} else {(151.0+84.0*phase.sin()) as u8}))?;
        }
        Ok(())
        })?;
    }
    let f=flicker(clock,reduce);
    let lantern_w=h*0.76;
    let lantern_x=if rtl {x+w-lantern_w-3.0}else{x+3.0};
    art(c,LANTERNS[f],[lantern_x,y+1.0,lantern_w,h-2.0],LIGHT);
    c.fill([x,y+h-1.0,w,1.0],GOLD)
}
pub fn field(c:&mut dyn GuiCanvas,[x,y,w,h]:Rect,search:bool) -> Result<(),GuiDrawError> {
    c.fill([x,y,w,h],WELL)?;c.fill([x,y+h-1.0,w,1.0],GOLD)?;
    if search { art(c,"waylight:trail_act_search",[x+2.0,y+3.0,9.0,9.0],DIM); }
    Ok(())
}
pub fn well(c:&mut dyn GuiCanvas,[x,y,w,h]:Rect,index:usize,tint:u32,strength:u8) {
    art(c,"waylight:trail_well",[x,y,w,h],tint);
    if strength>0 {art(c,"waylight:trail_glow",[x+2.0,y+3.0,w-4.0,h-3.0],alpha(tint,strength));}
    let side=h.min(23.0)-8.0;
    art(c,icons::SPRITES[index],[x+((w-side)*0.5).floor(),y+(h-side)*0.5+1.0,side,side],tint);
}
pub fn text(c:&mut dyn GuiCanvas,r:Rect,label:&Text,color:u32,right:Option<f32>) {
    let x=right.map_or(r[0],|w| (r[0]+r[2]-w).max(r[0]));
    let _=c.scope(&[],Some(r),&mut |c| c.text(label,[x,r[1]+2.0],color,true));
}
pub struct Stop<'a> {
    pub name:&'a Text, pub position:Option<[i32;3]>, pub dimension:&'a str, pub icon:usize,
    pub tint:u32, pub distance:Option<f64>, pub arrow:Option<usize>, pub favorite:bool,
    pub selected:bool,pub tracked:bool,pub danger:bool,pub hover:bool,pub scenery:bool,
    pub reduce:bool,pub clock:f32,pub pop_age:f32,pub shake_age:f32,
}
// Reserve a fixed star slot, a readable distance slot and a separate arrow.
fn stop_columns(w:f32, has_distance:bool) -> (f32,f32) {
    let info=if has_distance {(w*0.36).clamp(38.0,58.0)} else {0.0};
    let info_x=w-20.0-info;
    (info_x,(info_x-34.0-if has_distance {12.0}else{0.0}).max(0.0))
}
pub fn stop(c:&mut dyn GuiCanvas,[x,y,w,h]:Rect,p:&Stop<'_>) -> Result<(),GuiDrawError> {
    let accent=if p.danger {BAD} else if p.selected {GOLD} else {RIM};
    c.fill([x,y,w,h-1.0],accent)?;
    c.fill_gradient([x+1.0,y+1.0,w-2.0,h-3.0],if p.hover {PANEL} else {ROW_TOP},ROW_END)?;
    let side=w*0.45;
    if p.scenery { art(c,scene(p.dimension),[x+w-side-1.0,y+1.0,side,h-3.0],LIGHT); }
    let shake=shake(p.shake_age,p.reduce);
    let tint=if p.danger {BAD}else{p.tint};
    well(c,[x+3.0+shake,y+1.0,24.0,h-3.0],p.icon,tint,glow(p.distance,p.clock,p.reduce));
    // All captions on illustrated rows are kept over dark wells or shaded strips.
    let (info_x,label_w)=stop_columns(w,p.distance.is_some());
    // Shade the caption area, not the whole landscape, to keep both legible.
    c.fill([x+29.0,y+1.0,label_w+4.0,h-3.0],0x90101730)?;
    c.fill([x+info_x-11.0,y+4.0,w-info_x+7.0,h-9.0],SHADE)?;
    text(c,[x+31.0,y+1.0,label_w,11.0],p.name,LIGHT,None);
    if let Some([a,_,z])=p.position {
        let coords=tr("trail_coords","x %s  z %s",vec![Text::literal(a.to_string()),Text::literal(z.to_string())]);
        text(c,[x+31.0,y+11.0,label_w,11.0],&coords,DIM,None);
    }
    if let Some(i)=p.arrow { art(c,ARROWS[i],[x+info_x-10.0,y+7.0,9.0,9.0],INFO); }
    if let Some(d)=p.distance {text(c,[x+info_x+1.0,y+5.0,w-info_x-21.0,14.0],&crate::distance_text(d),LIGHT,None);}
    let sx=x+w-16.0;let sy=y+6.0;let scale=pop(p.pop_age,p.reduce);
    let star=if p.favorite {"waylight:trail_star_on"}else{"waylight:trail_star_off"};
    let color=if p.favorite {WARN}else{DIM};
    if scale>1.0 {
        c.scope(&[PoseOp::Translate(sx+4.5,sy+4.5),PoseOp::Scale(scale,scale)],None,&mut |c| {art(c,star,[-4.5,-4.5,9.0,9.0],color);Ok(())})?;
        for (dx,dy) in [(-2.0,0.0),(11.0,1.0),(4.0,11.0)] { c.fill([sx+dx,sy+dy,1.0,1.0],WARN)?; }
    } else {art(c,star,[sx,sy,9.0,9.0],color);}
    if p.tracked {
        let phase=if p.reduce {0.0}else{(p.clock*0.40).rem_euclid(5.0).floor()};
        for i in 0..8 {c.fill([x+31.0+(i as f32*5.0)+phase,y+h-2.0,2.0,1.0],tint)?;}
    }
    if p.selected && !p.reduce {
        let glint=if flicker(p.clock,false).is_multiple_of(2) {LIGHT}else{WARN};
        c.fill([x+28.0,y+1.0,1.0,1.0],glint)?;c.fill([x+w-3.0,y+h-3.0,1.0,1.0],glint)?;
    }
    Ok(())
}
pub fn campsite(c:&mut dyn GuiCanvas,[x,y,w,h]:Rect,clock:f32,reduce:bool) {
    let scale=h.min(40.0)/40.0; let left=x+(w-64.0*scale)*0.5;
    art(c,"waylight:trail_camp",[left,y,64.0*scale,40.0*scale],LIGHT);
    art(c,FLAMES[flicker(clock,reduce)],[left+42.0*scale,y+22.0*scale,9.0*scale,9.0*scale],LIGHT);
}
pub fn world_pose(distance:f64) -> (f64,f32) {
    let near=core::smoothstep(((distance-0.6)/2.4) as f32);
    (distance.clamp(0.0,48.0)*f64::from(0.62+0.38*near),near)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn row_slots_keep_distance_and_star_apart() {
        for w in [120.0,160.0,240.0,420.0] {
            let (info,label)=stop_columns(w,true);
            assert!(31.0+label<=info-10.0);
            assert!(w-info-21.0>=37.0);
            assert!(stop_columns(w,false).1>label);
        }
    }
    #[test] fn sectors_and_wrap() { for i in 0..8 {let a=i as f64*std::f64::consts::FRAC_PI_4;assert_eq!(bearing(a.sin(),a.cos()),Some(i));}assert_eq!(bearing(-0.001,1.0),Some(0));assert_eq!(bearing(0.0,0.0),None);assert_eq!(world_bearing(0.0,1.0,0.0),Some(0));assert_eq!(world_bearing(0.0,1.0,std::f64::consts::FRAC_PI_2),Some(6)); }
    #[test] fn states_and_budget_policies() {
        assert_eq!(glow(Some(60.0),0.0,false),112);assert_eq!(glow(Some(400.0),0.0,false),51);
        assert_eq!(glow(Some(1.0),42.0,true),178);assert_eq!(flicker(12.0,true),0);
        assert_eq!(pop(3.0,false),1.3);assert_eq!(pop(6.0,false),1.0);assert_eq!(pop(3.0,true),1.0);
        assert_eq!(shake(6.0,false),0.0);assert_eq!(shake(1.0,true),0.0);
        assert!(contains_folded("Garden البيت","den ال"));assert!(!contains_folded("Garden","denx"));
        assert_eq!(intro(0.0,false),0.0);assert_eq!(intro(0.0,true),1.0);
        assert!(new_pulse(0,true,false)<1.0);assert_eq!(new_pulse(0,true,true),1.0);
        assert!(!pager(4,4));assert!(pager(5,4));
        assert_eq!(world_pose(48.0),world_pose(300.0));assert_eq!(world_pose(0.3).1,0.0);assert_eq!(world_pose(3.0),(3.0,1.0));
        assert!(world_pose(1.0).0<1.0);
    }
}

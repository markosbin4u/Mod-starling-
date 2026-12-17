use std::{sync::{Arc, Mutex}, time::{Duration, Instant}};
use mod_api::{ClientHost, DrawContext, GuiCanvas, GuiDrawError, client::hud_layout::Blend, Text, client::widgets::{Button, ButtonSprites, ScreenWidget, ScreenWidgetId, ScreenWidgets, TextField}};
use crate::{COLORS, DEATH_ID, EDITOR, ID, State, core, distance_text, icons, lock, mark_icon, mark_rgb, mark_name, marker_glyph, tr, words};

type Rect = [f32; 4];
const ROW: f32 = 23.0;
const LIGHT: u32 = 0xfff3f7ff;
const DIM: u32 = 0xffcfdaea;
const ACCENT: u32 = 0xff75f8df;

#[derive(Clone, Copy)]
enum Action { Add, Edit, Track, Visible, Delete, Mute, Previous, Next, Close, Scope, Sort }
#[derive(Default)]
pub(crate) struct View {
    offset: f32, selected: Option<u32>, confirm: Option<(u32, Instant)>, failed: bool,
    query: String, scope: u8, order: u8, controls: Vec<(Action, ScreenWidgetId)>, rows: usize,
    count: usize,
}

struct Layout { panel: Rect, header: Rect, list: Rect, buttons: [Rect; 11], search: Rect, rows: usize }
impl Layout {
    fn new([width, height]: [f32; 2]) -> Option<Self> {
        let narrow = width < 225.0;
        let w = (width - if narrow { 8.0 } else { 76.0 }).min(368.0);
        let room = height - 16.0;
        if w < 144.0 || room < 107.0 { return None; }
        let rows = (((room - 84.0) / ROW).floor() as usize).clamp(1, 6);
        let h = 84.0 + rows as f32 * ROW;
        let x = if narrow { (width-w)*0.5 } else { ((width-w)*0.5).max(70.0) };
        let y = ((height-h)*0.5).max(16.0);
        let header_x = x.max(70.0);
        let header = [header_x,y,x+w-header_x,24.0];
        let buttons = std::array::from_fn(|i| {
            if i == 9 { return [x+w-96.0,y+25.0,49.0,16.0]; }
            if i == 10 { return [x+w-44.0,y+25.0,38.0,16.0]; }
            let (row,col,cols) = if i<4 { (0,i,4.0) } else { (1,i-4,5.0) };
            let cw = (w-14.0)/cols;
            [x+7.0+col as f32*cw,y+h-39.0+row as f32*19.0,cw-2.0,17.0]
        });
        Some(Self { panel: [x,y,w,h], header, list: [x+7.0,y+42.0,w-14.0,rows as f32*ROW], buttons, search: [x+7.0,y+25.0,w-106.0,16.0], rows })
    }
}

fn expired(start: Instant) -> bool { start.elapsed() >= Duration::from_secs(3) }

pub fn tick(host: &mut dyn ClientHost, state: &Mutex<State>) {
    if host.mod_screen() != Some(ID) { return; }
    let dashboard = lock(state).dashboard.as_ref().and_then(std::sync::Weak::upgrade);
    if let Some(view) = dashboard {
        let mut v = lock(&view);
        if v.confirm.is_some_and(|(_,at)| expired(at)) {
            v.confirm = None;
            drop(v);
            sync_controls(host,state,&view);
        }
    }
}

pub fn mount(host: &dyn ClientHost, state: Arc<Mutex<State>>, size: [f32; 2], widgets: &mut dyn ScreenWidgets) {
    let Some(layout) = Layout::new(size) else { return; };
    let initial = lock(&state).tracked;
    let view = Arc::new(Mutex::new(View { selected: initial, rows: layout.rows, ..View::default() }));
    let count = filtered(&lock(&state),&lock(&view),host).len();
    lock(&view).count = count;
    lock(&state).dashboard = Some(Arc::downgrade(&view));
    let buttons = layout.buttons;
    let rows = layout.rows;
    let search = layout.search;
    widgets.add_widget(Box::new(Panel { layout, state: Arc::clone(&state), view: Arc::clone(&view), painted: [None; 7], visual: 0.0, frame: None, drag: None }));
    let input = Arc::clone(&view);
    let input_state = Arc::clone(&state);
    widgets.add_text_field(TextField::new(search, 48).hint(words("search", "Search waypoints"))
        .on_change(move |value, host| {
            let mut view = lock(&input);
            view.query = value.trim().to_lowercase();
            view.offset = 0.0;
            view.selected = None;
            view.confirm = None;
            drop(view);
            sync_controls(host, &input_state, &input);
        }));
    let actions = [Action::Add, Action::Edit, Action::Track, Action::Visible, Action::Delete,
        Action::Mute, Action::Previous, Action::Next, Action::Close, Action::Scope, Action::Sort];
    for (i, action) in actions.into_iter().enumerate() {
        let s = Arc::clone(&state);
        let v = Arc::clone(&view);
        let (label, enabled) = control(action, &lock(&state), &lock(&view));
        let button = Button::new(buttons[i], label, move |_, host| apply(action, &s, &v, rows, host)).active(enabled);
        let id = widgets.add_button(action_button(button, action, buttons[i][2]));
        lock(&view).controls.push((action, id));
    }
}

fn control(action: Action, s: &State, v: &View) -> (Text, bool) {
    let selected = v.selected.and_then(|id| s.marks.iter().find(|m| m.id == id));
    match action {
        Action::Add => (words("new", "New"), true),
        Action::Edit => (words("edit", "Edit"), selected.is_some()),
        Action::Track => (if selected.is_some_and(|m| s.tracked == Some(m.id)) { words("untrack", "Untrack") } else { words("track", "Track") }, selected.is_some_and(|m| m.visible)),
        Action::Visible => (if selected.is_some_and(|m| !m.visible) { words("show", "Show") } else { words("hide", "Hide") }, selected.is_some()),
        Action::Delete => (if v.confirm.is_some() { words("confirm_short", "Confirm") } else { words("delete", "Delete") }, selected.is_some()),
        Action::Mute => (if s.muted { words("unmute", "Unmute") } else { words("mute", "Mute") }, true),
        Action::Previous => (words("previous", "‹"), v.count > v.rows && v.offset > 0.01),
        Action::Next => (words("next", "›"), v.offset+0.01 < v.count.saturating_sub(v.rows) as f32),
        Action::Close => (words("close", "Close"), true),
        Action::Scope => (match v.scope { 1 => words("local_short", "Local"), 2 => words("favorites_short", "Favorites"), _ => words("scope", "Filter") }, true),
        Action::Sort => (match v.order { 1 => words("nearest", "Nearest"), 2 => words("name_order", "Name"), _ => words("order", "Sort") }, true),
    }
}

fn sync_controls(host: &mut dyn ClientHost, state: &Mutex<State>, view: &Mutex<View>) {
    let updates = {
        let s = lock(state);
        let mut v = lock(view);
        v.count = filtered(&s,&v,host).len();
        let confirm = v.confirm.is_some();
        v.controls.iter().map(|&(action,id)| {
            let danger = matches!(action,Action::Delete) && confirm;
            (id,control(action,&s,&v),danger)
        }).collect::<Vec<_>>()
    };
    if let Some(widgets) = host.screen_widgets() {
        for (id, (text, enabled),danger) in updates {
            widgets.set_message(id, text);
            widgets.set_active(id, enabled);
            widgets.set_label_text_color(id, if danger { Some(0xffff8b8b) } else if !enabled { Some(0xffc9d4e1) } else { None });
        }
    }
}

fn apply(action: Action, state: &Mutex<State>, view: &Mutex<View>, rows: usize, host: &mut dyn ClientHost) {
    if matches!(action, Action::Close) { host.close_screen(); return; }
    let mut s = lock(state);
    let mut v = lock(view);
    s.ensure(host);
    v.failed = false;
    if !matches!(action, Action::Delete) { v.confirm = None; }
    match action {
        Action::Close => {}
        Action::Previous => v.offset = (v.offset-rows as f32).max(0.0),
        Action::Next => v.offset = (v.offset+rows as f32).min(filtered(&s,&v,host).len().saturating_sub(rows) as f32),
        Action::Scope => { v.scope = (v.scope+1)%3; v.offset = 0.0; v.selected = None; }
        Action::Sort => { v.order = (v.order+1)%3; v.offset = 0.0; }
        Action::Mute => s.muted = !s.muted,
        Action::Add | Action::Edit => {
            if matches!(action, Action::Edit) && v.selected.is_none() { return; }
            s.editing = if matches!(action, Action::Edit) { v.selected } else { None };
            drop(v);
            drop(s);
            let _ = host.mod_screen_open(EDITOR);
            return;
        }
        Action::Track => {
            if let Some(id) = v.selected.filter(|id| s.marks.iter().any(|m| m.id == *id && m.visible)) {
                s.tracked = if s.tracked == Some(id) { None } else { Some(id) };
            }
        }
        Action::Delete => {
            if let Some(id) = v.selected {
                if core::confirm_delete(v.confirm.map(|(pending,start)| (pending,start.elapsed().as_secs_f32())),id) {
                    v.failed = !s.change(|marks| { marks.retain(|m| m.id != id); true });
                    if !v.failed { v.selected = None; }
                    v.confirm = None;
                } else { v.confirm = Some((id,Instant::now())); }
            }
        }
        Action::Visible => {
            if let Some(id) = v.selected {
                v.failed = !s.change(|marks| {
                    let Some(mark) = marks.iter_mut().find(|m| m.id == id) else { return false };
                    mark.visible = !mark.visible;
                    true
                });
            }
        }
    }
    drop(v);
    drop(s);
    sync_controls(host, state, view);
}

fn filtered<'a>(state: &'a State, view: &View, host: &dyn ClientHost) -> Vec<&'a core::Mark> {
    let dim = host.dimension();
    let origin = host.local_player().and_then(|p| p.entity().position(host));
    let death_name = host.text_string(&words("last_death", "Last death")).to_lowercase();
    let mut marks: Vec<_> = state.marks.iter().rev().filter(|m| {
        let name = if m.id == DEATH_ID && m.name == "RIP" { death_name.clone() } else { m.name.to_lowercase() };
        (view.scope != 1 || m.dimension == dim) && (view.scope != 2 || m.favorite) && name.contains(&view.query)
    }).collect();
    if view.order == 1 {
        let distance = |m: &core::Mark| if m.dimension == dim { origin.map_or(f64::INFINITY, |p| core::distance(p, m.anchor())) } else { f64::INFINITY };
        marks.sort_by(|a,b| distance(a).total_cmp(&distance(b)));
    }
    if view.order == 2 { marks.sort_by_cached_key(|m| m.name.to_lowercase()); }
    marks
}

struct Panel {
    layout: Layout, state: Arc<Mutex<State>>, view: Arc<Mutex<View>>,
    painted: [Option<(u32, f32)>; 7], visual: f32, frame: Option<Instant>, drag: Option<Drag>,
}
struct Drag { start: [f32;2], offset: f32, moved: bool, last: f32, step: f32, time: Instant }

fn action_button(button: Button, action: Action, width: f32) -> Button {
    let icon = match action {
        Action::Add => "add", Action::Edit => "edit", Action::Track => "track", Action::Visible => "eye",
        Action::Mute => "mute", Action::Delete => "delete", _ => return stone_button(button),
    };
    if width < 66.0 { return stone_button(button); }
    let mut art = ButtonSprites::new(format!("waylight:action_{icon}"));
    art.highlighted = Some(format!("waylight:action_{icon}_focus"));
    art.label_offset = [6.0, 0.0];
    button.sprites(art)
}

fn stone_button(button: Button) -> Button {
    let mut art = ButtonSprites::new("waylight:stone");
    art.highlighted = Some("waylight:stone_focus".into());
    button.sprites(art)
}

fn frame(canvas: &mut dyn GuiCanvas, [x,y,w,h]: Rect) -> Result<(), GuiDrawError> {
    canvas.fill([x+1.0,y+2.0,w+2.0,h+1.0],0x66050910)?;
    canvas.fill([x+2.0,y,w-4.0,1.0],0xff1d2329)?;
    canvas.fill([x+2.0,y+h-1.0,w-4.0,1.0],0xff1d2329)?;
    canvas.fill([x+1.0,y+1.0,w-2.0,2.0],0xffa5adba)?;
    canvas.fill([x+1.0,y+h-3.0,w-2.0,2.0],0xff606a74)?;
    canvas.fill_gradient([x,y+2.0,4.0,h-4.0],0xff99a4b3,0xff515963)?;
    canvas.fill_gradient([x+w-4.0,y+2.0,4.0,h-4.0],0xff9aa5b4,0xff515963)?;
    canvas.fill_gradient([x+4.0,y+3.0,w-8.0,h-6.0],0xee172d38,0xdf0f1b29)?;
    Ok(())
}
fn header_finish(c: &mut dyn GuiCanvas, [x,y,w,h]: Rect, accent: u32) -> Result<(), GuiDrawError> {
    c.fill_gradient([x,y,w,h],0xff344d59,0xff172938)?;
    c.fill([x+1.0,y+1.0,w-2.0,1.0],0x926e8d99)?;
    c.fill([x+1.0,y+h-2.0,w-2.0,1.0],0xff101925)?;
    c.fill([x+1.0,y+h-1.0,w-2.0,1.0],0x66000000 | (accent & 0x00ffffff))?;
    c.fill([x+1.0,y+h-1.0,w.min(67.0)-2.0,1.0],accent)
}

fn icon_well(c: &mut dyn GuiCanvas, [x,y,w,h]: Rect, tint: u32, selected: bool) -> Result<(), GuiDrawError> {
    let color=tint & 0x00ffffff;
    c.fill_gradient([x+1.0,y,w-2.0,h],0xff101a28,0xff213243)?;
    c.fill([x,y+1.0,1.0,h-2.0],0x90000000 | color)?;
    c.fill([x+w-1.0,y+1.0,1.0,h-2.0],0x66000000 | color)?;
    c.fill([x+1.0,y,w-2.0,1.0],(if selected {0xcc000000} else {0x55000000}) | color)
}

fn contains([x,y,w,h]: Rect, [a,b]: [f32;2]) -> bool { a >= x && b >= y && a < x+w && b < y+h }

fn sprite(canvas: &mut dyn GuiCanvas, index: usize, rect: Rect, tint: u32) -> Result<(), GuiDrawError> {
    canvas.blit_sprite(icons::SPRITES[index],rect,None,tint,Blend::Textured)
}

fn dimension_chip(dim: &str) -> (Text,u32) {
    match dim {
        "minecraft:overworld" | "overworld" => (words("dim_overworld","Overworld"),0xffa8dc9c),
        "minecraft:the_nether" | "the_nether" => (words("dim_nether","Nether"),0xffffaa91),
        "minecraft:the_end" | "the_end" => (words("dim_end","End"),0xffd6b7fc),
        _ => (words("dim_custom","Custom"),DIM),
    }
}

fn clipped_text(c: &mut dyn GuiCanvas, rect: Rect, text: &Text, argb: u32) {
    let _ = c.scope(&[],Some(rect), &mut |c| c.text(text,[rect[0],rect[1]+2.0],argb,true));
}

impl ScreenWidget for Panel {
    fn bounds(&self) -> Rect { self.layout.list }
    fn render(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32;2], _: bool, _: bool, _: f32) {
        let now=Instant::now();
        let dt=self.frame.replace(now).map_or(1.0/60.0,|t| now.duration_since(t).as_secs_f32());
        let s=lock(&self.state);
        let v=lock(&self.view);
        let [x,y,w,h]=self.layout.panel;
        let [hx,hy,hw,hh]=self.layout.header;
        let [lx,ly,lw,lh]=self.layout.list;
        let marks=filtered(&s,&v,host);
        let max=marks.len().saturating_sub(self.layout.rows) as f32;
        self.visual=if s.reduce { v.offset.clamp(0.0,max) } else { core::scroll_step(self.visual,v.offset,max,dt) };
        let first=self.visual.floor() as usize;
        let partial=self.visual.fract()*ROW;
        let origin=host.local_player().and_then(|p| p.entity().position(host));
        let dim=host.dimension();
        let selected=v.selected.and_then(|id| s.marks.iter().find(|m| m.id==id));
        let confirming=v.confirm.filter(|(_,t)| !expired(*t)).and_then(|(id,_)| marks.iter().find(|m| m.id==id));
        let title=if let Some(m)=confirming { tr("confirm_named","Delete %s?",vec![mark_name(m)]) } else { words("title","Waylight") };
        let range=tr("range","%s–%s of %s",vec![Text::literal(if marks.is_empty() {0} else {first+1}.to_string()),Text::literal((first+self.layout.rows).min(marks.len()).to_string()),Text::literal(marks.len().to_string())]);
        let status=if v.failed || s.error { words("failed","Not saved: check the profile, name or waypoint limit") }
            else if s.muted { words("muted","All markers hidden · press Mute to restore") }
            else if selected.is_none() { words("pick_row","Select a waypoint") }
            else { range.clone() };
        let tracked=s.tracked.and_then(|id| s.marks.iter().find(|m| m.id==id)).map_or(ACCENT,|m| 0xff000000|mark_rgb(m));
        let accent_phase=(f64::from(host.gui_ticks())*0.036).rem_euclid(1.0) as f32;
        self.painted.fill(None);
        for (i,m) in marks.iter().skip(first).take(self.layout.rows+1).enumerate() {
            self.painted[i]=Some((m.id,ly+i as f32*ROW-partial));
        }
        let _=draw.draw_gui(&mut |c| {
            frame(c,[x,y+24.0,w,h-24.0])?;
            header_finish(c,[hx,hy,hw,hh],tracked)?;
            icon_well(c,[hx+2.0,hy+2.0,17.0,19.0],tracked,true)?;
            c.fill_gradient([x+5.0,y+h-40.0,w-10.0,36.0],0xff2a3f4d,0xff172531)?;
            let _=sprite(c,0,[hx+4.0,hy+4.0,14.0,14.0],tracked);
            if confirming.is_some() || hw<155.0 { clipped_text(c,[hx+20.0,hy+5.0,hw-23.0,14.0],&title,if confirming.is_some(){0xffffb3a9}else{LIGHT}); }
            else {
                clipped_text(c,[hx+20.0,hy+5.0,51.0,14.0],&title,LIGHT);
                let show_count=hw>=228.0 && selected.is_none() && !s.muted && !s.error && !v.failed;
                let right=if show_count {62.0} else if selected.is_some() && hw>=220.0 {22.0} else {5.0};
                c.fill([hx+70.0,hy+6.0,1.0,11.0],0xff52707e)?;
                clipped_text(c,[hx+75.0,hy+5.0,hw-75.0-right,14.0],&status,DIM);
                if let Some(m)=selected && hw>=220.0 {
                    let _=sprite(c,mark_icon(m),[hx+hw-19.0,hy+4.0,14.0,14.0],0xff000000|mark_rgb(m));
                }
            }
            if hw >= 228.0 && selected.is_none() && !s.muted && !s.error && !v.failed {
                icon_well(c,[hx+hw-61.0,hy+4.0,57.0,15.0],tracked,false)?;
                clipped_text(c,[hx+hw-57.0,hy+5.0,52.0,14.0],&range,DIM);
            }
            let _=c.blit_sprite("waylight:moss_left",[x,y+h-18.0,18.0,18.0],None,0xffffffff,Blend::Textured);
            let _=c.blit_sprite("waylight:moss_right",[x+w-18.0,y+h-18.0,18.0,18.0],None,0xffffffff,Blend::Textured);
            c.scope(&[],Some(self.layout.list),&mut |c| {
                if marks.is_empty() {
                    icon_well(c,[lx+4.0,ly+2.0,18.0,18.0],tracked,true)?;
                    let _=sprite(c,0,[lx+6.0,ly+4.0,14.0,14.0],tracked);
                    let empty=if s.marks.is_empty() { words("empty_start","Tap New to mark this spot") }
                        else { words("empty","No matching waypoints") };
                    clipped_text(c,[lx+27.0,ly+4.0,lw-31.0,16.0],&empty,LIGHT);
                }
                for (m,(_,by)) in marks.iter().skip(first).zip(self.painted.iter().flatten()) {
                    let selected=v.selected==Some(m.id);
                    let over=contains([lx,*by,lw,ROW],mouse);
                    let (top,bottom)=if selected {(0xff365970,0xff233a50)} else if m.id==DEATH_ID {(0xf24c3445,0xef2b2337)} else if over {(0xf1364f65,0xec263b50)} else {(0xf02b4153,0xec202e42)};
                    let tint=(if m.visible {0xff000000} else {0x96000000})|mark_rgb(m);
                    c.fill_gradient([lx,*by,lw,ROW-1.0],top,bottom)?;
                    c.fill([lx,*by,lw,1.0],if selected {0xffa1bacd} else {0x7098aabd})?;
                    c.fill([lx,*by+1.0,2.0,ROW-3.0],tint)?;
                    icon_well(c,[lx+4.0,*by+2.0,18.0,19.0],tint,selected)?;
                    let _=sprite(c,mark_icon(m),[lx+6.0,*by+4.0,14.0,14.0],tint);
                    if selected && !s.reduce {
                        // A soft traveling highlight: three tiny strips, never over text.
                        let edge=lx+2.0+(lw-26.0)*accent_phase;
                        for (offset,alpha) in [(0.0,0x26000000),(5.0,0xc0000000),(14.0,0x26000000)] {
                            c.fill([edge+offset,*by,if offset==5.0 {9.0} else {5.0},1.0],alpha | (tint & 0x00ffffff))?;
                        }
                    }
                    let same=m.dimension==dim;
                    let name=mark_name(m);
                    let chip=dimension_chip(&m.dimension);
                    let txt=if same { origin.map(|p| distance_text(core::distance(p,m.anchor()))) } else { None };
                    let show_chip=v.scope==0 || !same;
                    let text_width=txt.as_ref().map_or(0.0,|t| host.text_width(t) as f32).min(45.0);
                    let star_x=lx+lw-23.0;
                    let info_x=star_x-text_width-5.0;
                    if let Some(t)=txt { clipped_text(c,[info_x,*by+5.0,text_width+1.0,15.0],&t,DIM); }
                    let two_lines=show_chip && lw<240.0;
                    let chip_w=if show_chip && !two_lines { (host.text_width(&chip.0) as f32+8.0).min(70.0) } else { 0.0 };
                    let label_x=lx+24.0;
                    let label_w=(info_x-label_x-chip_w-3.0).max(1.0);
                    clipped_text(c,[label_x,*by+if two_lines{0.0}else{5.0},label_w,12.0],&name,LIGHT);
                    if show_chip {
                        let (cx,cy,cw)=if two_lines {(label_x,*by+10.0,label_w)} else {(info_x-chip_w-2.0,*by+5.0,chip_w)};
                        c.fill([cx,cy+1.0,cw,11.0],0xc91a2733)?;
                        clipped_text(c,[cx+2.0,cy,(cw-3.0).max(1.0),12.0],&chip.0,chip.1);
                    }
                    if s.tracked==Some(m.id) { c.fill([star_x-4.0,*by+9.0,2.0,5.0],tracked)?; }
                    clipped_text(c,[star_x+5.0,*by+5.0,16.0,14.0],&Text::literal(if m.favorite {"★"} else {"☆"}),if m.favorite {0xffffd478} else {DIM});
                }
                Ok(())
            })?;
            if max>0.0 {
                let bar=(lh*self.layout.rows as f32/marks.len() as f32).max(4.0);
                c.fill([lx+lw-1.0,ly+(lh-bar)*self.visual/max,1.0,bar],0xffacbed0)?;
            }
            Ok(())
        });
    }
    fn mouse_clicked(&mut self, _: &mut dyn ClientHost, at: [f32;2], button: i32, _: u32, _: bool) -> bool {
        if button!=0 || !contains(self.layout.list,at) { return false; }
        self.drag=Some(Drag {start:at,offset:lock(&self.view).offset,moved:false,last:at[1],step:0.0,time:Instant::now()});
        true
    }
    fn mouse_dragged(&mut self, _: &mut dyn ClientHost, at: [f32;2], button: i32, _: [f32;2], _: u32) -> bool {
        let Some(d)=&mut self.drag else {return false};
        if button!=0 {return false}
        d.moved |= core::is_drag(d.start,at);
        if d.moved {
            d.step=((d.last-at[1])/ROW).clamp(-1.2,1.2);
            d.last=at[1]; d.time=Instant::now();
            let mut v=lock(&self.view);
            let max=v.count.saturating_sub(v.rows);
            v.offset=core::drag_target(d.offset,(d.start[1]-at[1])/ROW,max);
            v.confirm=None;
        }
        true
    }
    fn mouse_released(&mut self, host: &mut dyn ClientHost, at: [f32;2], button: i32, _: u32) -> bool {
        if button!=0 { return false; }
        let Some(d)=self.drag.take() else { return false; };
        let mut s=lock(&self.state);
        let mut v=lock(&self.view);
        let moved=d.moved || core::is_drag(d.start,at);
        if moved {
            if !s.reduce && d.time.elapsed()<Duration::from_millis(120) {
                let max=v.count.saturating_sub(v.rows);
                v.offset=core::drag_target(v.offset,d.step*1.6,max);
            }
            v.confirm=None;
        } else if contains(self.layout.list,at) && let Some(&(id,_))=self.painted.iter().flatten().find(|(_,y)| at[1]>=*y && at[1]<*y+ROW) {
            v.confirm=None;
            v.failed=false;
            let [x,_,w,_]=self.layout.list;
            if at[0]>=x+w-23.0 {
                v.failed= !s.change(|marks| if let Some(m)=marks.iter_mut().find(|m| m.id==id) {m.favorite= !m.favorite;true} else {false});
                if !v.failed && v.scope==2 && s.marks.iter().any(|m| m.id==id && !m.favorite) && v.selected==Some(id) { v.selected=None; }
            } else if v.selected==Some(id) && s.marks.iter().any(|m| m.id==id && m.visible) {
                s.tracked=if s.tracked==Some(id) {None} else {Some(id)};
            } else { v.selected=Some(id); }
        }
        drop(v); drop(s);
        sync_controls(host,&self.state,&self.view);
        true
    }
    fn mouse_scrolled(&mut self, host: &mut dyn ClientHost, at: [f32;2], scroll: [f64;2], _: u32) -> bool {
        if !contains(self.layout.list,at) || !scroll[1].is_finite() || scroll[1]==0.0 { return false; }
        let mut v=lock(&self.view);
        v.offset=(v.offset-scroll[1].clamp(-3.0,3.0) as f32).clamp(0.0,v.count.saturating_sub(v.rows) as f32);
        v.confirm=None;
        drop(v);
        sync_controls(host,&self.state,&self.view);
        true
    }
}

struct Draft { name: String, color: usize, icon: usize, favorite: bool, failed: bool, pos: Option<[i32;3]>, save: Option<ScreenWidgetId> }

fn editor_cell(rect: Rect, i: usize, columns: usize, y: f32, height: f32) -> Rect {
    let cw=(rect[2]-14.0)/columns as f32;
    [rect[0]+7.0+(i%columns) as f32*cw,rect[1]+y+(i/columns) as f32*(height+1.0),cw-2.0,height]
}

pub fn mount_editor(host: &dyn ClientHost, state: Arc<Mutex<State>>, [width,height]: [f32;2], widgets: &mut dyn ScreenWidgets) {
    let narrow=width<225.0;
    let w=(width-if narrow {8.0}else{76.0}).min(368.0);
    if w<144.0 || height<123.0 { return; }
    let x=if narrow {(width-w)*0.5} else {((width-w)*0.5).max(70.0)};
    let y=((height-107.0)*0.5).max(16.0);
    let rect=[x,y,w,107.0];
    let (target,draft)={
        let s=lock(&state);
        let target=s.editing;
        let mark=target.and_then(|id| s.marks.iter().find(|m| m.id==id));
        let pos=mark.map(|m| m.pos).or_else(|| host.local_player().and_then(|p|p.entity().position(host)).map(|p|p.map(|c|c.floor() as i32)));
        (target,Draft {name:mark.map_or_else(String::new,|m|m.name.clone()),color:mark.map_or(0,|m|m.color),
            icon:mark.map_or(0,|m|m.icon),favorite:mark.is_some_and(|m|m.favorite),failed:false,pos,save:None})
    };
    let initial=draft.name.clone();
    let can_save= !initial.is_empty();
    let draft=Arc::new(Mutex::new(draft));
    widgets.add_widget(Box::new(Editor {rect,draft:Arc::clone(&draft)}));
    let field=Arc::clone(&draft);
    let field_id=widgets.add_text_field(TextField::new([x+7.0,y+24.0,w-14.0,15.0],24).value(initial)
        .hint(words("name_hint","Waypoint name")).on_change(move |name,host| {
            let (id,valid)={
                let mut d=lock(&field);
                d.name=core::valid_name(name).unwrap_or_default();
                d.failed=false;
                (d.save,!d.name.is_empty())
            };
            if let (Some(id),Some(widgets))=(id,host.screen_widgets()) { widgets.set_active(id,valid); }
        }));
    widgets.set_initial_focus(field_id);
    for i in 0..COLORS.len() {
        let d=Arc::clone(&draft);
        widgets.add_button(Button::new(editor_cell(rect,i,COLORS.len(),40.0,14.0),words("swatch","Color"),move |_,_|lock(&d).color=i).alpha(0.0));
    }
    for (i,(key,fallback)) in icons::LABELS.into_iter().enumerate() {
        let d=Arc::clone(&draft);
        widgets.add_button(Button::new(editor_cell(rect,i,6,55.0,16.0),words(key,fallback),move |_,_|lock(&d).icon=i)
            .alpha(0.0).tooltip(mod_api::client::widgets::WidgetTooltip::new(words(key,fallback))));
    }
    let fav=Arc::clone(&draft);
    let favorite_label=|enabled| Text::literal(if enabled {"★"}else{"☆"});
    widgets.add_button(stone_button(Button::new([x+(w-22.0)*0.5,y+90.0,22.0,15.0],favorite_label(lock(&draft).favorite),move |button,_|{
        let mut d=lock(&fav);
        d.favorite= !d.favorite;
        button.message=favorite_label(d.favorite);
    }).tooltip(mod_api::client::widgets::WidgetTooltip::new(words("favorite_tip","Toggle favorite"))).label_text_color(0xffffd57d)));
    widgets.add_button(stone_button(Button::new([x+w-56.0,y+90.0,49.0,15.0],words("cancel","Cancel"),move |_,host|{let _=host.mod_screen_open(ID);})));
    let save=Arc::clone(&draft);
    let id=widgets.add_button(stone_button(Button::new([x+7.0,y+90.0,49.0,15.0],words("save","Save"),move |_,host|{
        let mut s=lock(&state);
        let mut d=lock(&save);
        if d.name.is_empty() {return;}
        let ok=if let Some(id)=target {
            s.change(|marks|{
                let Some(mark)=marks.iter_mut().find(|m|m.id==id) else {return false};
                mark.name.clone_from(&d.name); mark.color=d.color; mark.icon=d.icon; mark.favorite=d.favorite;
                true
            })
        } else {s.add_styled(host,Some(&d.name),Some((d.color,d.icon,d.favorite))).is_some()};
        d.failed= !ok;
        if ok {drop(d);drop(s);let _=host.mod_screen_open(ID);}
    }).active(can_save)));
    lock(&draft).save=Some(id);
}

struct Editor { rect: Rect, draft: Arc<Mutex<Draft>> }
fn picker_rim(c: &mut dyn GuiCanvas, [x,y,w,h]: Rect, selected: bool, hover: bool) -> Result<(),GuiDrawError> {
    c.fill([x,y,w,h],if selected {ACCENT}else if hover {0xffc9d5df}else{0xff687483})?;
    c.fill_gradient([x+1.0,y+1.0,w-2.0,h-2.0],0xff394655,0xff202b38)
}
impl ScreenWidget for Editor {
    fn bounds(&self)->Rect {self.rect}
    fn active(&self)->bool {false}
    fn render(&mut self, _: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32;2], _:bool, _:bool, _:f32) {
        let [x,y,w,h]=self.rect;
        let hx=x.max(70.0);
        let hw=x+w-hx;
        let d=lock(&self.draft);
        let tint=0xff000000|COLORS[d.color];
        let preview=if d.failed {words("save_failed","Could not save")}
            else if d.name.is_empty(){words("invalid_name","Enter a waypoint name")}
            else {Text::literal(&d.name)};
        let _=draw.draw_gui(&mut |c|{
            frame(c,[x,y+24.0,w,h-24.0])?;
            header_finish(c,[hx,y,hw,24.0],tint)?;
            icon_well(c,[hx+2.0,y+2.0,18.0,20.0],tint,true)?;
            let _=c.scope(&[],Some([hx+2.0,y,18.0,22.0]),&mut |c| c.text(&marker_glyph(d.icon,COLORS[d.color]),[hx+3.0,y+8.0],tint,false));
            clipped_text(c,[hx+22.0,y+1.0,hw-25.0,11.0],&preview,LIGHT);
            if let Some([a,b,z])=d.pos {
                clipped_text(c,[hx+22.0,y+11.0,hw-25.0,12.0],&Text::literal(format!("{a}, {b}, {z}")),DIM);
            }
            for (i,rgb) in COLORS.into_iter().enumerate() {
                let r=editor_cell(self.rect,i,COLORS.len(),40.0,14.0);
                picker_rim(c,r,i==d.color,contains(r,mouse))?;
                c.fill([r[0]+3.0,r[1]+3.0,r[2]-6.0,r[3]-6.0],0xff000000|rgb)?;
            }
            for i in 0..icons::COUNT {
                let r=editor_cell(self.rect,i,6,55.0,16.0);
                picker_rim(c,r,i==d.icon,contains(r,mouse))?;
                let _=sprite(c,i,[r[0]+(r[2]-14.0)*0.5,r[1]+1.0,14.0,14.0],tint);
            }
            Ok(())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_targets_and_header_avoid_both_reserved_corners() {
        fn overlaps(a:Rect,b:Rect)->bool {a[0]<b[0]+b[2]&&b[0]<a[0]+a[2]&&a[1]<b[1]+b[3]&&b[1]<a[1]+a[3]}
        for size in [[320.0,130.0],[360.0,180.0],[440.0,200.0],[160.0,123.0]] {
            let l=Layout::new(size).unwrap();
            let [x,y,w,h]=l.panel;
            for r in l.buttons.into_iter().chain([l.search,l.header,l.list,[x,y+24.0,w,h-24.0]]) {
                let [a,b,c,d]=r;
                assert!(a>=0.0 && b>=0.0 && a+c<=size[0]+0.01 && b+d<=size[1]+0.01);
                assert!(!overlaps(r,[0.0,0.0,70.0,40.0]));
                assert!(!overlaps(r,[size[0]-70.0,0.0,70.0,16.0]));
            }
            for r in l.buttons.into_iter().chain([l.search]) {assert!(!overlaps(r,l.list));}
            assert!(l.list[3] / l.rows as f32 >= 22.0);
        }
    }
}

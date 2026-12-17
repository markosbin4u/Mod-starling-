use std::{sync::{Arc, Mutex}, time::{Duration, Instant}};
use mod_api::{ClientHost, DrawContext, Text, client::widgets::{Button, ButtonSprites, ScreenWidget, ScreenWidgetId, ScreenWidgets, TextField}};
use crate::{COLORS, DEATH_ID, EDITOR, ID, State, core, icons, lock, mark_icon, mark_rgb, mark_name, trail::{self, BAD, DARK, DIM, GOLD, INFO, LIGHT, RIM, WELL, WARN}, tr, words};

type Rect = [f32; 4];
const ROW: f32 = 23.0;

#[derive(Clone, Copy)]
enum Action { Add, Edit, Track, Visible, Delete, Mute, Previous, Next, Close, Scope, Sort }
#[derive(Default)]
pub(crate) struct View {
    offset: f32, selected: Option<u32>, confirm: Option<(u32, Instant)>, failed: bool,
    query: String, scope: u8, order: u8, controls: Vec<(Action, ScreenWidgetId)>, rows: usize,
    count: usize,
    favorite_pop: Option<(u32,Instant)>,
}

struct Layout { panel: Rect, header: Rect, list: Rect, buttons: [Rect; 11], search: Rect, rows: usize }
impl Layout {
    fn new([width, height]: [f32; 2]) -> Option<Self> {
        let narrow = width < 225.0;
        let w = (width - if narrow { 8.0 } else { 76.0 }).min(368.0);
        let room = height - 16.0;
        if w < 144.0 || room < 107.0 { return None; }
        let extra = if height >= 210.0 {14.0} else if height >= 145.0 {11.0} else {0.0};
        let rows = (((room - 84.0 - extra) / ROW).floor() as usize).clamp(1, 6);
        let h = 84.0 + extra + rows as f32 * ROW;
        let x = if narrow { (width-w)*0.5 } else { ((width-w)*0.5).max(70.0) };
        let y = ((height-h)*0.5).max(16.0);
        let header_x = x.max(70.0);
        let header = [header_x,y,x+w-header_x,24.0+extra];
        let buttons = std::array::from_fn(|i| {
            if i == 9 { return [x+w-96.0,y+25.0+extra,49.0,16.0]; }
            if i == 10 { return [x+w-44.0,y+25.0+extra,38.0,16.0]; }
            let (row,col,cols) = if i<4 { (0,i,4.0) } else { (1,i-4,5.0) };
            let cw = (w-14.0)/cols;
            [x+7.0+col as f32*cw,y+h-39.0+row as f32*19.0,cw-2.0,17.0]
        });
        Some(Self { panel: [x,y,w,h], header, list: [x+7.0,y+42.0+extra,w-14.0,rows as f32*ROW], buttons, search: [x+7.0,y+25.0+extra,w-106.0,16.0], rows })
    }
}

fn expired(start: Instant) -> bool { start.elapsed() >= Duration::from_secs(3) }

pub fn tick(host: &mut dyn ClientHost, state: &Mutex<State>) {
    if host.mod_screen() != Some(ID) { return; }
    let dashboard = lock(state).dashboard.as_ref().and_then(std::sync::Weak::upgrade);
    if let Some(view) = dashboard {
        let s=lock(state);
        let reduce=s.reduce;
        let empty=s.marks.is_empty();
        drop(s);
        let mut v = lock(&view);
        let new_button=v.controls.iter().find_map(|(a,id)|matches!(a,Action::Add).then_some(*id));
        if v.confirm.is_some_and(|(_,at)| expired(at)) {
            v.confirm = None;
            drop(v);
            sync_controls(host,state,&view);
        } else {
            drop(v);
        }
        let pulse=trail::new_pulse(host.gui_ticks(),empty,reduce);
        if let (Some(id),Some(w))=(new_button,host.screen_widgets())
            && w.child(id).is_some_and(|child|(child.alpha-pulse).abs()>0.02)
        {w.set_alpha(id,pulse); }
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
    widgets.add_widget(Box::new(Panel { layout, state: Arc::clone(&state), view: Arc::clone(&view), painted: [None; 7], visual: 0.0, frame: None, opened: Instant::now(), drag: None }));
    let input = Arc::clone(&view);
    let input_state = Arc::clone(&state);
    widgets.add_text_field(TextField::new([search[0]+13.0,search[1]+1.0,search[2]-15.0,search[3]-2.0], 48).bordered(false).hint(words("search", "Search waypoints"))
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
        if matches!(action,Action::Previous|Action::Next) { widgets.set_visible(id,trail::pager(count,rows)); }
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
            (id,control(action,&s,&v),danger,!matches!(action,Action::Previous|Action::Next)||trail::pager(v.count,v.rows))
        }).collect::<Vec<_>>()
    };
    if let Some(widgets) = host.screen_widgets() {
        for (id, (text, enabled),danger,visible) in updates {
            widgets.set_message(id, text);
            widgets.set_active(id, enabled);
            widgets.set_visible(id,visible);
            widgets.set_label_text_color(id, if danger {Some(BAD)} else if !enabled {Some(DIM)} else {None});
        }
    }
}

fn apply(action: Action, state: &Mutex<State>, view: &Mutex<View>, rows: usize, host: &mut dyn ClientHost) {
    if matches!(action, Action::Close) { host.close_screen(); return; }
    let mut s = lock(state);
    let mut v = lock(view);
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
            if s.path.is_none() {
                drop(v);
                drop(s);
                let _ = host.open_chat("/waypoint profile ");
                return;
            }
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

struct Filtered<'a> { rows: [Option<&'a core::Mark>;core::MAX_MARKS+1], count:usize }
impl<'a> Filtered<'a> {
    fn len(&self)->usize {self.count}
    fn is_empty(&self)->bool {self.count==0}
    fn iter(&self)->impl Iterator<Item=&'a core::Mark>+'_ {self.rows[..self.count].iter().flatten().copied()}
}
fn filtered<'a>(state: &'a State, view: &View, host: &dyn ClientHost) -> Filtered<'a> {
    let dim=host.dimension();
    let mut out=Filtered {rows:[None;core::MAX_MARKS+1],count:0};
    let death_name=(!view.query.is_empty()).then(||host.text_string(&words("last_death","Last death")));
    for m in state.marks.iter().rev() {
        if (view.scope==1 && m.dimension!=dim) || (view.scope==2 && !m.favorite) {continue;}
        let name=if m.id==DEATH_ID && m.name=="RIP" {death_name.as_deref().unwrap_or(&m.name)} else {&m.name};
        if !trail::contains_folded(name,&view.query) {continue;}
        out.rows[out.count]=Some(m);out.count+=1;
    }
    if view.order!=0 {
        let origin=host.local_player().and_then(|p|p.entity().position(host));
        let rank=|m:&core::Mark| if m.dimension==dim {origin.map_or(f64::INFINITY,|p|core::distance(p,m.anchor()))}else{f64::INFINITY};
        out.rows[..out.count].sort_unstable_by(|a,b| match (a,b) {
            (Some(a),Some(b)) if view.order==1 =>rank(a).total_cmp(&rank(b)).then(a.id.cmp(&b.id)),
            (Some(a),Some(b))=>a.name.chars().flat_map(char::to_lowercase).cmp(b.name.chars().flat_map(char::to_lowercase)).then(a.id.cmp(&b.id)),
            _=>std::cmp::Ordering::Equal,
        });
    }
    out
}

struct Panel {
    layout: Layout, state: Arc<Mutex<State>>, view: Arc<Mutex<View>>,
    painted: [Option<(u32, f32)>; 7], visual: f32, frame: Option<Instant>, opened: Instant, drag: Option<Drag>,
}
struct Drag { start: [f32;2], offset: f32, moved: bool, last: f32, step: f32, time: Instant }

fn action_button(button: Button, action: Action, width: f32) -> Button {
    let icon=match action {
        Action::Add=>"add", Action::Edit=>"edit", Action::Track=>"track", Action::Visible=>"eye", Action::Mute=>"mute",
        Action::Delete=>"delete",Action::Close=>"close",Action::Scope=>"scope",Action::Sort=>"sort",_=>"plain",
    };
    flat_button(button,if width>=47.0 {icon}else{"plain"})
}
fn flat_button(button:Button, icon:&str) -> Button {
    let mut art=ButtonSprites::new(format!("waylight:trail_btn_{icon}"));
    art.highlighted=Some(format!("waylight:trail_btn_{icon}_focus"));
    art.disabled=Some(format!("waylight:trail_btn_{icon}_disabled"));
    if icon!="plain" {art.label_offset=[5.0,0.0];}
    button.sprites(art)
}
fn flat_plain(button:Button)->Button {flat_button(button,"plain")}
fn contains([x,y,w,h]: Rect, [a,b]: [f32;2]) -> bool { a >= x && b >= y && a < x+w && b < y+h }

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
        let tracked=s.tracked.and_then(|id| s.marks.iter().find(|m| m.id==id)).map_or(GOLD,|m| trail::OPAQUE|mark_rgb(m));
        let clock=host.gui_ticks() as f32+now.duration_since(self.opened).as_secs_f32().fract();
        let camera=host.camera();
        let rtl=host.language_right_to_left();
        self.painted.fill(None);
        for (i,m) in marks.iter().skip(first).take(self.layout.rows+1).enumerate() {
            self.painted[i]=Some((m.id,ly+i as f32*ROW-partial));
        }
        let _=draw.draw_gui(&mut |c| {
            trail::frame(c,[x,y+hh,w,h-hh])?;
            trail::header(c,[hx,hy,hw,hh],tracked,clock,s.reduce,s.scenery,(trail::intro(self.opened.elapsed().as_secs_f32(),s.reduce),rtl))?;
            trail::field(c,self.layout.search,true)?;
            if hw>=125.0 && confirming.is_none() {
                let pill=(host.text_width(&range) as f32+8.0).clamp(46.0,hw*0.46);
                let px=if rtl {hx+4.0}else{hx+hw-pill-4.0};
                c.fill([px,hy+5.0,pill,14.0],trail::SHADE)?;
                trail::text(c,[px+3.0,hy+6.0,pill-6.0,12.0],&range,INFO,rtl.then(||host.text_width(&range) as f32));
                let tx=if rtl {px+pill+4.0}else{hx+31.0};let tw=if rtl {hx+hw-tx-31.0}else{px-tx-4.0};
                if tw>18.0 {
                    trail::text(c,[tx,hy+3.0,tw,13.0],&title,LIGHT,rtl.then(||host.text_width(&title) as f32));
                    if hh>=32.0 {trail::text(c,[tx,hy+15.0,tw,13.0],&status,DIM,rtl.then(||host.text_width(&status) as f32));}
                } else {trail::text(c,[hx+30.0,hy+5.0,hw-35.0,14.0],&title,LIGHT,None);}
            } else {
                trail::text(c,[hx+if rtl {4.0}else{30.0},hy+5.0,hw-34.0,15.0],&title,if confirming.is_some(){BAD}else{LIGHT},rtl.then(||host.text_width(&title) as f32));
            }
            c.scope(&[],Some(self.layout.list),&mut |c| {
                if marks.is_empty() {
                    let empty=if s.path.is_none() { words("profile_tap_new", "Tap New to choose a save") } else if s.marks.is_empty() { words("empty_start","Tap New to mark this spot") } else { words("empty","No matching waypoints") };
                    if s.marks.is_empty() && lh>=44.0 {
                        if s.scenery {trail::campsite(c,[lx,ly+1.0,lw,lh-14.0],clock,s.reduce);}
                        let tw=host.text_width(&empty) as f32;
                        trail::text(c,[lx+((lw-tw)*0.5).max(3.0),ly+(lh-14.0).min(44.0),lw-6.0,14.0],&empty,WARN,None);
                    } else { trail::text(c,[lx+7.0,ly+3.0,lw-14.0,16.0],&empty,WARN,rtl.then(||host.text_width(&empty) as f32)); }
                }
                for (m,(_,by)) in marks.iter().skip(first).zip(self.painted.iter().flatten()) {
                    let same=m.dimension==dim;
                    let a=m.anchor();
                    let distance=origin.filter(|_|same).map(|p|core::distance(p,a));
                    let arrow=camera.as_ref().filter(|_|distance.is_some()).and_then(|cam| {
                        let delta:[f64;3]=std::array::from_fn(|i| a[i]-cam.position[i]);
                        let yaw=f64::from(cam.yaw).to_radians();
                        trail::world_bearing(delta[0],delta[2],yaw)
                    });
                    let name=mark_name(m);
                    trail::stop(c,[lx,*by,lw,ROW],&trail::Stop {
                        name:&name,position:Some(m.pos),dimension:&m.dimension,icon:mark_icon(m),tint:trail::alpha(mark_rgb(m),if m.visible{255}else{145}),
                        distance,arrow,favorite:m.favorite,selected:v.selected==Some(m.id),tracked:s.tracked==Some(m.id),danger:confirming.is_some_and(|d|d.id==m.id),
                        hover:contains([lx,*by,lw,ROW],mouse),scenery:s.scenery,reduce:s.reduce,clock,
                        pop_age:v.favorite_pop.filter(|(id,_)|*id==m.id).map_or(6.0,|(_,at)|at.elapsed().as_secs_f32()*20.0),
                        shake_age:v.confirm.filter(|(id,_)|*id==m.id).map_or(6.0,|(_,at)|at.elapsed().as_secs_f32()*20.0),
                    })?;
                }
                Ok(())
            })?;
            if max>0.0 {
                let bar=(lh*self.layout.rows as f32/marks.len() as f32).max(4.0);
                c.fill([lx+lw-1.0,ly+(lh-bar)*self.visual/max,1.0,bar],RIM)?;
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
                if !v.failed {v.favorite_pop=Some((id,Instant::now()));}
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
    let field_id=widgets.add_text_field(TextField::new([x+10.0,y+25.0,w-20.0,13.0],24).bordered(false).value(initial)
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
    widgets.add_button(flat_plain(Button::new([x+(w-22.0)*0.5,y+90.0,22.0,15.0],favorite_label(lock(&draft).favorite),move |button,_|{
        let mut d=lock(&fav);
        d.favorite= !d.favorite;
        button.message=favorite_label(d.favorite);
    }).tooltip(mod_api::client::widgets::WidgetTooltip::new(words("favorite_tip","Toggle favorite"))).label_text_color(WARN)));
    widgets.add_button(flat_plain(Button::new([x+w-56.0,y+90.0,49.0,15.0],words("cancel","Cancel"),move |_,host|{let _=host.mod_screen_open(ID);})));
    let save=Arc::clone(&draft);
    let id=widgets.add_button(flat_plain(Button::new([x+7.0,y+90.0,49.0,15.0],words("save","Save"),move |_,host|{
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
impl ScreenWidget for Editor {
    fn bounds(&self)->Rect {self.rect}
    fn active(&self)->bool {false}
    fn render(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32;2], _:bool, _:bool, _:f32) {
        let [x,y,w,h]=self.rect;
        let hx=x.max(70.0);
        let hw=x+w-hx;
        let d=lock(&self.draft);
        let tint=trail::OPAQUE|COLORS[d.color];
        let preview=if d.failed {words("save_failed","Could not save")}
            else if d.name.is_empty(){words("invalid_name","Enter a waypoint name")}
            else {Text::literal(&d.name)};
        let _=draw.draw_gui(&mut |c|{
            trail::frame(c,[x,y+24.0,w,h-24.0])?;
            trail::stop(c,[hx,y,hw,23.0],&trail::Stop {name:&preview,position:d.pos,dimension:host.dimension(),icon:d.icon,tint,
                distance:None,arrow:None,favorite:d.favorite,selected:true,tracked:false,danger:d.failed,hover:false,scenery:false,
                reduce:true,clock:0.0,pop_age:6.0,shake_age:6.0})?;
            trail::field(c,[x+7.0,y+24.0,w-14.0,15.0],false)?;
            for (i,rgb) in COLORS.into_iter().enumerate() {
                let [a,b,cw,ch]=editor_cell(self.rect,i,COLORS.len(),40.0,14.0);
                c.fill([a,b,cw,ch],if i==d.color{GOLD}else{WELL})?;
                c.fill([a+1.0,b+1.0,cw-2.0,ch-2.0],DARK)?;
                trail::art(c,"waylight:trail_orb",[a+((cw-12.0)*0.5).floor(),b+1.0,12.0,12.0],trail::OPAQUE|rgb);
            }
            for i in 0..icons::COUNT {
                let [a,b,cw,ch]=editor_cell(self.rect,i,6,55.0,16.0);
                c.fill([a,b,cw,ch],if i==d.icon{GOLD}else if contains([a,b,cw,ch],mouse){RIM}else{WELL})?;
                c.fill([a+1.0,b+1.0,cw-2.0,ch-2.0],DARK)?;
                let width=(cw-2.0).min(23.0);
                trail::well(c,[a+(cw-width)*0.5,b+1.0,width,14.0],i,tint,if i==d.icon{160}else{0});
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
            for r in l.buttons.into_iter().chain([l.search,l.header,l.list,[x,y+l.header[3],w,h-l.header[3]]]) {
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

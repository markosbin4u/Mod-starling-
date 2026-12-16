use std::sync::{Arc, Mutex};
use mod_api::{ClientHost, DrawContext, GuiCanvas, GuiDrawError, client::hud_layout::{Blend, PoseOp}, Identifier, ItemIdLookup, ItemStack, Text, client::widgets::{Button, ButtonSprites, ScreenWidget, ScreenWidgetId, ScreenWidgets, TextField}};
use crate::{COLORS, DEATH_ID, EDITOR, ICONS, ID, State, core, lock, mark_name, marker_label, tr, words};

type Rect = [f32; 4];
const ROW: f32 = 23.0;
const LIGHT: u32 = 0xfff3f7ff;
const DIM: u32 = 0xffaebfd3;
const ACCENT: u32 = 0xff75f8df;

#[derive(Clone, Copy)]
enum Action { Add, Edit, Track, Visible, Delete, Mute, Previous, Next, Close, Scope, Sort }
#[derive(Default)]
struct View { offset: usize, selected: Option<u32>, confirm: Option<u32>, failed: bool, query: String, scope: u8, order: u8, controls: Vec<(Action, ScreenWidgetId)> }

struct Layout { panel: Rect, list: Rect, buttons: [Rect; 11], search: Rect, rows: usize }
impl Layout {
    fn new([width, height]: [f32; 2]) -> Option<Self> {
        let w = (width - 16.0).min(368.0);
        let room = height - 10.0;
        if w < 144.0 || room < 109.0 { return None; }
        let rows = (((room - 86.0) / ROW).floor() as usize).clamp(1, 6);
        let h = 86.0 + rows as f32 * ROW;
        let (x, y) = ((width-w)*0.5, (height-h)*0.5);
        let buttons = std::array::from_fn(|i| {
            if i == 8 { return [x+w-57.0,y+4.0,50.0,17.0]; }
            if i == 9 { return [x+w-113.0,y+24.0,54.0,16.0]; }
            if i == 10 { return [x+w-55.0,y+24.0,48.0,16.0]; }
            let col = (w-26.0)/4.0;
            [x+7.0+(i%4) as f32*(col+4.0), y+h-42.0+(i/4) as f32*21.0,col,18.0]
        });
        Some(Self { panel: [x,y,w,h], list: [x+7.0,y+43.0,w-14.0,rows as f32*ROW], buttons, search: [x+7.0,y+24.0,w-124.0,16.0], rows })
    }
}

pub fn mount(state: Arc<Mutex<State>>, size: [f32; 2], widgets: &mut dyn ScreenWidgets) {
    let Some(layout) = Layout::new(size) else { return; };
    let initial = lock(&state).tracked;
    let view = Arc::new(Mutex::new(View { selected: initial, ..View::default() }));
    let buttons = layout.buttons;
    let rows = layout.rows;
    let search = layout.search;
    widgets.add_widget(Box::new(Panel { layout, state: Arc::clone(&state), view: Arc::clone(&view), painted: [None; 6], drag: None }));
    let input = Arc::clone(&view);
    let input_state = Arc::clone(&state);
    widgets.add_text_field(TextField::new(search, 48).hint(words("search", "Search waypoints"))
        .on_change(move |value, host| {
            let mut view = lock(&input);
            view.query = value.trim().to_lowercase();
            view.offset = 0;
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
        Action::Previous => (words("previous", "‹"), true),
        Action::Next => (words("next", "›"), true),
        Action::Close => (words("close", "Close"), true),
        Action::Scope => (match v.scope { 1 => words("local_short", "Local"), 2 => words("favorites_short", "Favorites"), _ => words("scope", "Filter") }, true),
        Action::Sort => (match v.order { 1 => words("nearest", "Nearest"), 2 => words("name_order", "Name"), _ => words("order", "Sort") }, true),
    }
}

fn sync_controls(host: &mut dyn ClientHost, state: &Mutex<State>, view: &Mutex<View>) {
    let updates = {
        let s = lock(state);
        let v = lock(view);
        v.controls.iter().map(|&(action, id)| (id, control(action, &s, &v))).collect::<Vec<_>>()
    };
    if let Some(widgets) = host.screen_widgets() {
        for (id, (text, enabled)) in updates {
            widgets.set_message(id, text);
            widgets.set_active(id, enabled);
        }
    }
}

fn scroll_offset(offset: usize, delta: isize, total: usize, rows: usize) -> usize {
    let max = total.saturating_sub(rows);
    offset.min(max).saturating_add_signed(delta).min(max)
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
        Action::Previous => v.offset = scroll_offset(v.offset, -(rows as isize), filtered(&s, &v, host).len(), rows),
        Action::Next => v.offset = scroll_offset(v.offset, rows as isize, filtered(&s, &v, host).len(), rows),
        Action::Scope => { v.scope = (v.scope+1)%3; v.offset = 0; v.selected = None; }
        Action::Sort => { v.order = (v.order+1)%3; v.offset = 0; }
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
                if v.confirm == Some(id) {
                    v.failed = !s.change(|marks| { marks.retain(|m| m.id != id); true });
                    if !v.failed { v.selected = None; }
                    v.confirm = None;
                } else { v.confirm = Some(id); }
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
    layout: Layout,
    state: Arc<Mutex<State>>,
    view: Arc<Mutex<View>>,
    painted: [Option<u32>; 6],
    drag: Option<Drag>,
}

struct Drag { y: f32, offset: usize, selected: Option<u32>, last_step: isize }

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
    canvas.fill_gradient([x+4.0,y+3.0,w-8.0,h-6.0],0xd0344358,0xaa18242f)?;
    Ok(())
}
fn contains([x,y,w,h]: Rect, [a,b]: [f32;2]) -> bool { a >= x && b >= y && a < x+w && b < y+h }

impl ScreenWidget for Panel {
    fn bounds(&self) -> Rect { self.layout.list }
    fn active(&self) -> bool { true }
    fn render(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32;2], _: bool, _: bool, _: f32) {
        let s = lock(&self.state);
        let v = lock(&self.view);
        let [x,y,w,h] = self.layout.panel;
        let [lx,ly,lw,_] = self.layout.list;
        let marks = filtered(&s, &v, host);
        let offset = scroll_offset(v.offset, 0, marks.len(), self.layout.rows);
        let subtitle = if v.failed || s.error { words("failed", "Not saved: check the profile, name or waypoint limit") }
            else if let Some(mark) = v.confirm.and_then(|id| s.marks.iter().find(|m| m.id == id)) { tr("confirm_named", "Delete %s?", vec![mark_name(mark)]) }
            else if s.muted { words("muted", "All markers hidden · press Mute to restore") }
            else { tr("status", "%s · %s · %s/%s", vec![
                match v.scope { 1 => words("this_dim", "This dimension"), 2 => words("favorites_short", "Favorites"), _ => words("all_dims", "All dimensions") },
                match v.order { 1 => words("nearest", "Nearest"), 2 => words("name_order", "Name"), _ => words("recent", "Recent") },
                Text::literal((offset+self.layout.rows).min(marks.len()).to_string()), Text::literal(marks.len().to_string()),
            ]) };
        let title = words("title", "Waylight");
        let dimension = host.dimension();
        let origin = host.local_player().and_then(|p| p.entity().position(host));
        self.painted.fill(None);
        for (slot, mark) in self.painted.iter_mut().zip(marks.iter().skip(offset).take(self.layout.rows)) {
            *slot = Some(mark.id);
        }
        let _ = draw.draw_gui(&mut |canvas| {
            frame(canvas, self.layout.panel)?;
            let _ = canvas.fill_gradient([x+3.0,y+2.0,w-6.0,20.0],0xff949fae,0xff5e6978);
            let _ = canvas.fill([x+4.0,y+21.0,w-8.0,1.0],0xff282e35);
            let _ = canvas.fill([x+5.0,y+23.0,w-10.0,18.0],0xff28323e);
            let _ = canvas.fill_gradient([x+4.0,y+h-44.0,w-8.0,41.0],0xff727b84,0xff414b54);
            let _ = canvas.blit_sprite("waylight:moss_left",[x,y+h-19.0,19.0,19.0],None,0xffffffff,Blend::Textured);
            let _ = canvas.blit_sprite("waylight:moss_right",[x+w-19.0,y+h-19.0,19.0,19.0],None,0xffffffff,Blend::Textured);
            if let Ok(id) = Identifier::parse("minecraft:compass")
                && let Some(key) = ItemIdLookup::item_key_of(host, &id)
            { let _ = canvas.item(&ItemStack::of(key), [x+6.0,y+3.0], 0); }
            if v.confirm.is_some() || v.failed || s.error {
                let _ = canvas.scope(&[], Some([x+25.0,y+4.0,w-85.0,16.0]), &mut |canvas| canvas.text(&subtitle,[x+25.0,y+7.0],0xffffdfae,true));
            } else {
                let _ = canvas.text(&title,[x+25.0,y+7.0],LIGHT,true);
            }
            if w >= 156.0 && v.confirm.is_none() && !v.failed && !s.error {
                let _ = canvas.fill([x+75.0,y+5.0,1.0,13.0],0xffa4afbd);
                let _ = canvas.scope(&[], Some([x+79.0,y+5.0,w-139.0,16.0]), &mut |canvas| canvas.text(&subtitle,[x+79.0,y+7.0],LIGHT,true));
            }
            if marks.is_empty() { let _ = canvas.text(&words("empty", "No matching waypoints"),[lx+4.0,ly+6.0],DIM,false); }
            for (i,m) in marks.iter().skip(offset).take(self.layout.rows).enumerate() {
                let by = ly + i as f32*ROW;
                let rect = [lx,by,lw,ROW-2.0];
                let color = if m.visible { 0xff000000 | COLORS[if m.id == DEATH_ID { 6 } else { m.color }] } else { DIM };
                let selected = v.selected == Some(m.id);
                let (rim, top, bottom) = if selected { (0xff89acc6,0xf04c627e,0xef304862) }
                    else if contains(rect, mouse) { (0xff788aa1,0xee45556c,0xeb303f53) }
                    else { (0xd05c6b7f,0xde37465b,0xde253144) };
                let _ = canvas.fill([lx+1.0,by,lw-2.0,ROW-2.0],rim);
                let _ = canvas.fill_gradient([lx+2.0,by+1.0,lw-4.0,ROW-4.0],top,bottom);
                let _ = canvas.fill([lx,by+2.0,3.0,ROW-6.0],color);
                if m.id == DEATH_ID { let _ = canvas.text(&Text::literal("✕"),[lx+8.0,by+5.0], color,true); }
                else if !(m.icon == 1 && canvas.blit_sprite("waylight:home",[lx+6.0,by+4.0,14.0,14.0],None,
                    if m.visible { 0xffffffff } else { 0x90ffffff },Blend::Textured).is_ok())
                    && let Ok(id) = Identifier::parse(ICONS[m.icon].1)
                    && let Some(key) = ItemIdLookup::item_key_of(host, &id)
                {
                    let _ = canvas.scope(&[PoseOp::Translate(lx+6.0,by+4.0), PoseOp::Scale(0.875,0.875)], None, &mut |canvas| {
                        canvas.item_tinted(&ItemStack::of(key), [0.0,0.0], 0, if m.visible { 0xffffffff } else { 0x90ffffff })
                    });
                }
                let label = mark_name(m);
                let _ = canvas.scope(&[], Some([lx+25.0,by,(lw-if selected && lw >= 248.0 { 193.0 } else { 110.0 }).max(0.0),ROW-2.0]), &mut |canvas| canvas.text(&label,[lx+25.0,by+5.0],if m.visible { LIGHT } else { DIM },false));
                let info = if m.dimension == dimension {
                    let d = origin.map_or(0.0, |p| core::distance(p,m.anchor()));
                    tr("meters", "%s m", vec![Text::literal(format!("{d:.0}"))])
                } else { words("other_dim", "Other dimension") };
                if selected && lw >= 248.0 {
                    let [mx,my,mz] = m.pos;
                    let coords = Text::literal(format!("{mx}, {my}, {mz}"));
                    let _ = canvas.scope(&[], Some([lx+lw-164.0,by,78.0,ROW-2.0]), &mut |canvas| canvas.text(&coords,[lx+lw-164.0,by+6.0],DIM,false));
                }
                let _ = canvas.scope(&[], Some([lx+lw-80.0,by,64.0,ROW-2.0]), &mut |canvas| {
                    let tx = (lx+lw-17.0-host.text_width(&info) as f32).max(lx+lw-80.0);
                    canvas.text(&info,[tx,by+6.0],color,true)
                });
                {
                    let (symbol, tint) = if !m.visible { ("–", DIM) } else if s.tracked == Some(m.id) { ("◆", ACCENT) } else if m.favorite { ("★", 0xffffd57d) } else { ("›", DIM) };
                    let _ = canvas.text(&Text::literal(symbol),[lx+lw-11.0,by+5.0],tint,false);
                }
            }
            Ok(())
        });
    }
    fn mouse_clicked(&mut self, host: &mut dyn ClientHost, at: [f32;2], button: i32, _: u32, _: bool) -> bool {
        if button != 0 || !contains(self.layout.list,at) { return false; }
        let offset = at[1] - self.layout.list[1];
        let index = (offset/ROW).floor() as usize;
        let state = lock(&self.state);
        let mut view = lock(&self.view);
        let start = scroll_offset(view.offset, 0, filtered(&state, &view, host).len(), self.layout.rows);
        self.drag = Some(Drag { y: at[1], offset: start, selected: view.selected, last_step: 0 });
        if offset % ROW < ROW-2.0 {
            view.selected = self.painted.get(index).copied().flatten();
        }
        view.confirm = None;
        view.failed = false;
        drop(view);
        drop(state);
        sync_controls(host, &self.state, &self.view);
        true
    }
    fn mouse_dragged(&mut self, host: &mut dyn ClientHost, at: [f32;2], button: i32, _: [f32;2], _: u32) -> bool {
        let Some(drag) = &mut self.drag else { return false };
        if button != 0 { return false; }
        let delta = ((drag.y-at[1])/(ROW*0.75)).trunc() as isize;
        if delta != drag.last_step {
            drag.last_step = delta;
            let start = (drag.offset, drag.selected);
            self.scroll(host, delta, Some(start));
        }
        true
    }
    fn mouse_released(&mut self, _: &mut dyn ClientHost, _: [f32;2], button: i32, _: u32) -> bool {
        button == 0 && self.drag.take().is_some()
    }
    fn mouse_scrolled(&mut self, host: &mut dyn ClientHost, at: [f32;2], scroll: [f64;2], _: u32) -> bool {
        if !contains(self.layout.list, at) || scroll[1] == 0.0 { return false; }
        self.scroll(host, if scroll[1] > 0.0 { -1 } else { 1 }, None);
        true
    }
}

impl Panel {
    fn scroll(&self, host: &mut dyn ClientHost, delta: isize, from_drag: Option<(usize, Option<u32>)>) {
        let state = lock(&self.state);
        let mut view = lock(&self.view);
        let total = filtered(&state, &view, host).len();
        let (start, selected) = from_drag.unwrap_or((view.offset, view.selected));
        view.offset = scroll_offset(start, delta, total, self.layout.rows);
        view.selected = selected;
        view.confirm = None;
        drop(view);
        drop(state);
        sync_controls(host, &self.state, &self.view);
    }

}

struct Draft { name: String, color: usize, icon: usize, favorite: bool, failed: bool }
const ICON_LABELS: [(&str, &str); 9] = [
    ("symbol_diamond", "Pin"), ("symbol_home", "Home"), ("symbol_flag", "Flag"),
    ("symbol_gem", "Gem"), ("symbol_chest", "Loot"), ("symbol_skull", "Skull"), ("symbol_cross", "Cross"),
    ("symbol_mine", "Mine"), ("symbol_portal", "Portal"),
];

pub fn mount_editor(state: Arc<Mutex<State>>, [width,height]: [f32; 2], widgets: &mut dyn ScreenWidgets) {
    let w = (width - 12.0).min(360.0);
    if w < 148.0 || height < 108.0 { return; }
    let x = (width-w)*0.5;
    let y = (height-100.0)*0.5;
    let (target, draft) = {
        let s = lock(&state);
        let target = s.editing;
        let mark = target.and_then(|id| s.marks.iter().find(|m| m.id == id));
        (target, Draft { name: mark.map_or_else(String::new, |m| m.name.clone()), color: mark.map_or(0, |m| m.color), icon: mark.map_or(0, |m| m.icon), favorite: mark.is_some_and(|m| m.favorite), failed: false })
    };
    let initial = draft.name.clone();
    let draft = Arc::new(Mutex::new(draft));
    widgets.add_widget(Box::new(Editor { rect: [x,y,w,100.0], draft: Arc::clone(&draft) }));
    let field = Arc::clone(&draft);
    widgets.add_text_field(TextField::new([x+7.0,y+19.0,w-14.0,16.0], 48).value(initial)
        .hint(words("name_hint", "Waypoint name" )).on_change(move |name,_| lock(&field).name = core::clean_name(name)));
    let cell = (w-14.0)/COLORS.len() as f32;
    let icon_cell = (w-14.0)/ICONS.len() as f32;
    for (i, rgb) in COLORS.into_iter().enumerate() {
        let d = Arc::clone(&draft);
        widgets.add_button(stone_button(Button::new([x+7.0+i as f32*cell,y+38.0,cell-2.0,16.0],Text::literal("■"),move |_,_| lock(&d).color=i).label_text_color(0xff000000 | rgb)));
    }
    for (i, ((symbol,_),(key,fallback))) in ICONS.into_iter().zip(ICON_LABELS).enumerate() {
        let d = Arc::clone(&draft);
        let label = if icon_cell >= 39.0 { words(key, fallback) } else { Text::literal(symbol) };
        widgets.add_button(stone_button(Button::new([x+7.0+i as f32*icon_cell,y+56.0,icon_cell-2.0,17.0],label,move |_,_| lock(&d).icon=i)));
    }
    let fav = Arc::clone(&draft);
    let fav_label = |on| Text::literal(if on { "★" } else { "☆" });
    widgets.add_button(stone_button(Button::new([x+(w-22.0)*0.5,y+78.0,22.0,17.0],fav_label(lock(&draft).favorite),move |button,_| {
        let mut d = lock(&fav);
        d.favorite = !d.favorite;
        button.message = fav_label(d.favorite);
    }).tooltip(mod_api::client::widgets::WidgetTooltip::new(words("favorite_tip", "Toggle favorite"))).label_text_color(0xffffd57d)));
    widgets.add_button(Button::new([x+w-62.0,y+78.0,55.0,17.0],words("cancel", "Cancel"),move |_,host| { let _ = host.mod_screen_open(ID); }));
    widgets.add_button(Button::new([x+7.0,y+78.0,52.0,17.0],words("save", "Save"),move |_,host| {
        let mut s = lock(&state);
        let mut d = lock(&draft);
        let ok = if let Some(id) = target {
            s.change(|marks| {
                let Some(mark) = marks.iter_mut().find(|m| m.id==id) else { return false };
                if !d.name.is_empty() { mark.name.clone_from(&d.name); }
                mark.color=d.color;
                mark.icon=d.icon;
                mark.favorite=d.favorite;
                true
            })
        } else {
            s.add_styled(host, (!d.name.is_empty()).then_some(d.name.as_str()), Some((d.color,d.icon,d.favorite))).is_some()
        };
        d.failed = !ok;
        if ok { drop(d); drop(s); let _ = host.mod_screen_open(ID); }
    }));
}

struct Editor { rect: Rect, draft: Arc<Mutex<Draft>> }
impl ScreenWidget for Editor {
    fn bounds(&self) -> Rect { self.rect }
    fn active(&self) -> bool { false }
    fn render(&mut self, _: &dyn ClientHost, draw: &mut dyn DrawContext, _: [f32;2], _: bool, _: bool, _: f32) {
        let [x,y,w,h] = self.rect;
        let d = lock(&self.draft);
        let cell = (w-14.0)/COLORS.len() as f32;
        let icon_cell = (w-14.0)/ICONS.len() as f32;
        let header = if d.failed { words("save_failed", "Could not save") } else { words("design", "Design waypoint") };
        let name = if d.name.is_empty() { words("preview", "Preview") } else { Text::literal(&d.name) };
        let preview = marker_label(ICONS[d.icon].0, Some(name), None, COLORS[d.color]);
        let preview_x = if w >= 205.0 { x+105.0 } else { x+7.0 };
        let _ = draw.draw_gui(&mut |canvas| {
            frame(canvas, self.rect)?;
            let _ = canvas.fill_gradient([x+3.0,y+2.0,w-6.0,15.0],0xff949fae,0xff5e6978);
            let _ = canvas.blit_sprite("waylight:moss_right",[x+w-14.0,y+h-14.0,14.0,14.0],None,0xffffffff,Blend::Textured);
            if w >= 205.0 || d.failed { let _ = canvas.text(&header,[x+7.0,y+5.0],LIGHT,true); }
            if !d.failed {
                let _ = canvas.fill([preview_x-2.0,y+3.0,x+w-preview_x-3.0,13.0],0xc02c3442);
                let _ = canvas.scope(&[], Some([preview_x,y+3.0,x+w-preview_x-6.0,13.0]), &mut |canvas| canvas.text(&preview,[preview_x,y+5.0],LIGHT,true));
            }
            let _ = canvas.fill([x+7.0+cell*d.color as f32,y+54.0,cell-2.0,2.0],ACCENT);
            let _ = canvas.fill([x+7.0+icon_cell*d.icon as f32,y+73.0,icon_cell-2.0,2.0],ACCENT);
            Ok(())
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn row_scroll_clamps_after_filtering_and_at_both_edges() {
        assert_eq!(scroll_offset(4, 2, 12, 4), 6);
        assert_eq!(scroll_offset(6, -10, 12, 4), 0);
        assert_eq!(scroll_offset(4, 10, 12, 4), 8);
        assert_eq!(scroll_offset(8, 0, 2, 4), 0);
        assert_eq!(scroll_offset(8, -1, 6, 4), 1);
    }
    #[test]
    fn native_targets_are_inside_compact_panel_and_outside_list() {
        for size in [[320.0,130.0],[440.0,200.0],[160.0,123.0]] {
            let layout = Layout::new(size).unwrap();
            let [x,y,w,h] = layout.panel;
            for [a,b,c,d] in layout.buttons.into_iter().chain([layout.search]) {
                assert!(a>=x && b>=y && a+c<=x+w+0.01 && b+d<=y+h+0.01);
                assert!(!contains(layout.list,[a+c*0.5,b+d*0.5]));
            }
        }
    }
}

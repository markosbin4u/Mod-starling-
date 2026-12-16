use std::sync::{Arc, Mutex};
use mod_api::{ClientHost, DrawContext, Identifier, ItemIdLookup, ItemStack, Text, client::widgets::{Button, ScreenWidget, ScreenWidgets, TextField}};
use crate::{COLORS, DEATH_ID, ICONS, State, core, lock, tr, words};

type Rect = [f32; 4];
const ROW: f32 = 21.0;
const LIGHT: u32 = 0xfff3f7ff;
const DIM: u32 = 0xffaebfd3;
const ACCENT: u32 = 0xff75f8df;

#[derive(Clone, Copy)]
enum Action { Add, Rename, Track, Visible, Icon, Color, Delete, Mute, Previous, Next, Close }
#[derive(Default)]
struct View { page: usize, selected: Option<u32>, confirm: Option<u32>, failed: bool, name: String }

struct Layout { panel: Rect, list: Rect, field: Rect, buttons: [Rect; 11], rows: usize }
impl Layout {
    fn new([width, height]: [f32; 2]) -> Option<Self> {
        let w = (width - 16.0).min(352.0);
        let room = height - 10.0;
        if w < 132.0 || room < 106.0 { return None; }
        let rows = (((room - 85.0) / ROW).floor() as usize).clamp(1, 6);
        let h = 85.0 + rows as f32 * ROW;
        let (x, y) = ((width-w)*0.5, (height-h)*0.5);
        let buttons = std::array::from_fn(|i| {
            if i == 10 { return [x+w-57.0,y+4.0,50.0,17.0]; }
            let col = (w-30.0)/5.0;
            [x+7.0+(i%5) as f32*(col+4.0), y+h-42.0+(i/5) as f32*21.0,col,18.0]
        });
        Some(Self { panel: [x,y,w,h], list: [x+7.0,y+23.0,w-14.0,rows as f32*ROW], field: [x+7.0,y+h-63.0,w-14.0,17.0], buttons, rows })
    }
}

pub fn mount(state: Arc<Mutex<State>>, size: [f32; 2], widgets: &mut dyn ScreenWidgets) {
    let Some(layout) = Layout::new(size) else { return; };
    let initial = lock(&state).tracked;
    let view = Arc::new(Mutex::new(View { selected: initial, ..View::default() }));
    let field = layout.field;
    let buttons = layout.buttons;
    let rows = layout.rows;
    widgets.add_widget(Box::new(Panel { layout, state: Arc::clone(&state), view: Arc::clone(&view) }));
    let input = Arc::clone(&view);
    widgets.add_text_field(TextField::new(field, 48).hint(words("hint", "Type a name, then Add or Rename"))
        .on_change(move |value, _| lock(&input).name = core::clean_name(value)));
    let actions = [
        (Action::Add, words("add", "Add here")), (Action::Rename, words("rename", "Rename")),
        (Action::Icon, words("icon", "Icon")), (Action::Color, words("color", "Color")), (Action::Track, words("track", "Track")),
        (Action::Visible, words("visibility", "Show/hide")), (Action::Mute, words("mute", "Mute")),
        (Action::Delete, words("delete", "Delete")), (Action::Previous, words("previous", "‹")),
        (Action::Next, words("next", "›")), (Action::Close, words("close", "Close")),
    ];
    for (i, (action, label)) in actions.into_iter().enumerate() {
        let s = Arc::clone(&state);
        let v = Arc::clone(&view);
        widgets.add_button(Button::new(buttons[i], label, move |_, host| apply(action, &s, &v, rows, host)));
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
        Action::Previous => v.page = v.page.saturating_sub(1),
        Action::Next => v.page = (v.page+1).min(s.marks.len().div_ceil(rows).saturating_sub(1)),
        Action::Mute => s.muted = !s.muted,
        Action::Add => {
            let name = (!v.name.is_empty()).then_some(v.name.as_str());
            if let Some(id) = s.add(host, name) { v.selected = Some(id); v.page = (s.marks.len()-1) / rows; }
            else { v.failed = true; }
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
        Action::Rename | Action::Visible | Action::Color | Action::Icon => {
            if let Some(id) = v.selected {
                v.failed = !s.change(|marks| {
                    let Some(m) = marks.iter_mut().find(|m| m.id == id) else { return false };
                    match action {
                        Action::Rename if !v.name.is_empty() => m.name.clone_from(&v.name),
                        Action::Visible => m.visible = !m.visible,
                        Action::Color => m.color = (m.color+1) % COLORS.len(),
                        Action::Icon => m.icon = (m.icon+1) % ICONS.len(),
                        _ => return false,
                    }
                    true
                });
            }
        }
    }
}

struct Panel { layout: Layout, state: Arc<Mutex<State>>, view: Arc<Mutex<View>> }
fn contains([x,y,w,h]: Rect, [a,b]: [f32;2]) -> bool { a >= x && b >= y && a < x+w && b < y+h }

impl ScreenWidget for Panel {
    fn bounds(&self) -> Rect { self.layout.list }
    fn active(&self) -> bool { true }
    fn render(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32;2], _: bool, _: bool, _: f32) {
        let s = lock(&self.state);
        let v = lock(&self.view);
        let [x,y,w,h] = self.layout.panel;
        let [lx,ly,lw,_] = self.layout.list;
        let page = v.page.min(s.marks.len().div_ceil(self.layout.rows).saturating_sub(1));
        let subtitle = if v.failed || s.error { words("failed", "Not saved: check the profile, name or waypoint limit") }
            else if v.confirm.is_some() { words("confirm", "Press Delete again to confirm") }
            else if s.muted { words("muted", "All markers hidden · press Mute to restore") }
            else { tr("profile", "%s  ·  page %s", vec![Text::literal(s.profile.clone()), Text::literal((page+1).to_string())]) };
        let title = words("title", "Waylight");
        let _ = draw.draw_gui(&mut |canvas| {
            let _ = canvas.fill([x-2.0,y-2.0,w+4.0,h+4.0],0xe0081019);
            let _ = canvas.fill_gradient([x,y,w,h],0xff243448,0xff101925);
            let _ = canvas.fill([x,y,2.0,h],ACCENT);
            let _ = canvas.text(&title,[x+8.0,y+7.0],ACCENT,true);
            let _ = canvas.scope(&[], Some([x+65.0,y+5.0,(w-125.0).max(0.0),16.0]), &mut |canvas| canvas.text(&subtitle,[x+67.0,y+7.0],DIM,false));
            if s.marks.is_empty() { let _ = canvas.text(&words("empty", "Add a waypoint at your location"),[lx+4.0,ly+6.0],DIM,false); }
            for (i,m) in s.marks.iter().skip(page*self.layout.rows).take(self.layout.rows).enumerate() {
                let by = ly + i as f32*ROW;
                let rect = [lx,by,lw,ROW-2.0];
                let color = if m.visible { 0xff000000 | COLORS[m.color] } else { DIM };
                let selected = v.selected == Some(m.id);
                let bg = if selected { 0xff285968 } else if contains(rect, mouse) { 0xff32475b } else { 0xff1a2b3b };
                let _ = canvas.fill(rect,bg);
                let _ = canvas.fill([lx,by,2.0,ROW-2.0],color);
                if let Ok(id) = Identifier::parse(ICONS[m.icon].1)
                    && let Some(key) = ItemIdLookup::item_key_of(host, &id)
                { let _ = canvas.item(&ItemStack::of(key), [lx+5.0,by+1.0], 0); }
                let label = if m.id == DEATH_ID && m.name == "RIP" { words("last_death", "Last death") } else { Text::literal(&m.name) };
                let _ = canvas.scope(&[], Some([lx+25.0,by,(lw-110.0).max(0.0),ROW-2.0]), &mut |canvas| canvas.text(&label,[lx+25.0,by+5.0],if m.visible { LIGHT } else { DIM },false));
                let info = if m.dimension == host.dimension() {
                    let d = host.local_player().and_then(|p| p.entity().position(host)).map_or(0.0, |p| core::distance(p,m.anchor()));
                    tr("meters", "%s m", vec![Text::literal(format!("{d:.0}"))])
                } else { words("other_dim", "Other dimension") };
                let _ = canvas.scope(&[], Some([lx+lw-82.0,by,70.0,ROW-2.0]), &mut |canvas| canvas.text(&info,[lx+lw-80.0,by+5.0],color,false));
                if s.tracked == Some(m.id) { let _ = canvas.text(&Text::literal("◆"),[lx+lw-11.0,by+5.0],ACCENT,false); }
            }
            Ok(())
        });
    }
    fn mouse_clicked(&mut self, _: &mut dyn ClientHost, at: [f32;2], button: i32, _: u32, _: bool) -> bool {
        if button != 0 || !contains(self.layout.list,at) { return false; }
        let state = lock(&self.state);
        let mut view = lock(&self.view);
        let page = view.page.min(state.marks.len().div_ceil(self.layout.rows).saturating_sub(1));
        let index = ((at[1]-self.layout.list[1])/ROW).floor() as usize;
        let Some(mark) = state.marks.get(page*self.layout.rows+index) else { return false };
        view.selected = Some(mark.id);
        view.confirm = None;
        view.failed = false;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn native_targets_are_inside_compact_panel_and_outside_list() {
        for size in [[320.0,130.0],[440.0,200.0],[160.0,116.0]] {
            let layout = Layout::new(size).unwrap();
            let [x,y,w,h] = layout.panel;
            for [a,b,c,d] in layout.buttons.into_iter().chain([layout.field]) {
                assert!(a>=x && b>=y && a+c<=x+w+0.01 && b+d<=y+h+0.01);
                assert!(!contains(layout.list,[a+c*0.5,b+d*0.5]));
            }
        }
    }
}

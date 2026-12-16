use std::sync::{Arc, Mutex};
use mod_api::{ClientHost, DrawContext, Text, client::widgets::ScreenWidget};
use crate::{COLORS, State, core, lock, tr, words};

type Rect = [f32; 4];
const H: f32 = 18.0;
const ROW: f32 = 23.0;
const LIGHT: u32 = 0xffe9f5ff;
const DIM: u32 = 0xffa8bccd;
const ACCENT: u32 = 0xff65efe5;

#[derive(Clone, Copy)]
enum Action { Add, Track, Visible, Color, Delete, Mute, Previous, Next, Close, Select(u32) }
struct Cell { rect: Rect, label: Text, action: Action, color: u32, selected: bool }

pub struct Panel {
    state: Arc<Mutex<State>>,
    size: [f32; 2],
    page: usize,
    selected: Option<u32>,
    confirm: Option<u32>,
    failed: bool,
}

impl Panel {
    pub fn new(state: Arc<Mutex<State>>, size: [f32; 2]) -> Self {
        Self { state, size, page: 0, selected: None, confirm: None, failed: false }
    }
    fn geometry(&self) -> (Rect, usize) {
        let [w, h] = self.size;
        let width = (w - 16.0).clamp(0.0, 320.0);
        let available = (h - 16.0).max(0.0);
        let rows = (((available - 82.0) / ROW).floor() as usize).clamp(1, 5);
        let height = (82.0 + rows as f32 * ROW).min(available);
        ([(w - width) * 0.5, (h - height) * 0.5, width, height], rows)
    }
    fn cells(&self, s: &State) -> Vec<Cell> {
        let ([x, y, w, h], count) = self.geometry();
        if h < 105.0 || w < 100.0 { return vec![]; }
        let pages = s.marks.len().div_ceil(count).max(1);
        let page = self.page.min(pages - 1);
        let col = (w - 28.0) / 4.0;
        let mut cells = Vec::with_capacity(13);
        for (i, mark) in s.marks.iter().skip(page * count).take(count).enumerate() {
            let label = if s.tracked == Some(mark.id) { format!("◆  {}", mark.name) } else { mark.name.clone() };
            cells.push(Cell { rect: [x+8.0,y+31.0+i as f32*ROW,w-16.0,H], label: Text::literal(label), action: Action::Select(mark.id), color: if mark.visible { 0xff000000 | COLORS[mark.color] } else { DIM }, selected: self.selected == Some(mark.id) });
        }
        let bottom = y + h - 47.0;
        let buttons = [
            (Action::Add, words("add", "Add here")), (Action::Track, words("track", "Track")),
            (Action::Visible, words("visibility", "Show/hide")), (Action::Color, words("color", "Color")),
            (Action::Delete, if self.confirm.is_some() { words("confirm", "Confirm") } else { words("delete", "Delete") }),
            (Action::Mute, if s.muted { words("unmute", "Show all") } else { words("mute", "Mute") }),
            (Action::Previous, words("previous", "‹")), (Action::Next, words("next", "›")),
        ];
        for (i, (action, label)) in buttons.into_iter().enumerate() {
            cells.push(Cell { rect: [x+8.0+(i%4) as f32*(col+4.0),bottom+(i/4) as f32*22.0,col,H], label, action, color: LIGHT, selected: false });
        }
        cells.push(Cell { rect: [x+w-54.0,y+6.0,46.0,H], label: words("close", "Close"), action: Action::Close, color: LIGHT, selected: false });
        cells
    }
}

fn contains([x,y,w,h]: Rect, [px,py]: [f32;2]) -> bool { px >= x && py >= y && px < x+w && py < y+h }

impl ScreenWidget for Panel {
    fn bounds(&self) -> Rect { [0.0, 0.0, self.size[0], self.size[1]] }
    fn active(&self) -> bool { true }
    fn render(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, mouse: [f32;2], _: bool, _: bool, _: f32) {
        self.size = draw.size();
        let s = lock(&self.state);
        let ([x,y,w,h], count) = self.geometry();
        if h < 105.0 || w < 100.0 { return; }
        let cells = self.cells(&s);
        let page = self.page.min(s.marks.len().div_ceil(count).max(1) - 1);
        let subtitle = if self.failed || s.error { words("failed", "Not saved: check the profile, name or waypoint limit") }
            else if let Some(mark) = s.marks.iter().find(|m| Some(m.id) == self.selected) {
                let [a,b,c] = mark.pos;
                let coords = Text::literal(format!("{a}, {b}, {c}"));
                if host.dimension() == mark.dimension {
                    let distance = host.local_player().and_then(|p| p.entity().position(host)).map_or(0.0, |p| core::distance(p, mark.anchor()));
                    tr("detail", "%s  ·  %s m", vec![coords, Text::literal(format!("{distance:.0}"))])
                } else { tr("other", "%s  ·  other dimension", vec![coords]) }
            } else { tr("profile", "%s  ·  page %s", vec![Text::literal(s.profile.clone()), Text::literal((page+1).to_string())]) };
        let title = words("title", "Waylight");
        let empty = s.marks.is_empty();
        drop(s);
        let _ = draw.draw_gui(&mut |canvas| {
            let _ = canvas.fill([x-2.0,y-2.0,w+4.0,h+4.0],0xc007121c);
            let _ = canvas.fill_gradient([x,y,w,h],0xff142638,0xff0a1421);
            let _ = canvas.fill([x,y,2.0,h],ACCENT);
            let _ = canvas.text(&title,[x+9.0,y+7.0],ACCENT,true);
            if w >= 180.0 {
                let _ = canvas.scope(&[], Some([x+8.0,y+18.0,w-63.0,12.0]), &mut |canvas| {
                    canvas.text(&subtitle,[x+9.0,y+19.0],DIM,false)
                });
            }
            if empty { let _ = canvas.text(&words("empty", "Add a waypoint at your location"),[x+9.0,y+36.0],DIM,false); }
            for c in &cells {
                let [bx,by,bw,bh] = c.rect;
                let fill = if c.selected { 0xff255365 } else if contains(c.rect,mouse) { 0xff294052 } else { 0xff182b3b };
                let _ = canvas.fill(c.rect,fill);
                let _ = canvas.fill([bx, by, 2.0, bh], c.color);
                // Scissor labels inside their own cards, including custom Arabic names.
                let _ = canvas.scope(&[], Some([bx+3.0,by,bw-4.0,bh]), &mut |canvas| {
                    canvas.text(&c.label,[bx+5.0,by+5.0],c.color,false)
                });
            }
            Ok(())
        });
    }
    fn mouse_clicked(&mut self, host: &mut dyn ClientHost, at: [f32;2], button: i32, _: u32, _: bool) -> bool {
        if button != 0 { return false; }
        let mut state = lock(&self.state);
        state.ensure(host);
        let Some(action) = self.cells(&state).into_iter().find(|cell| contains(cell.rect,at)).map(|c|c.action) else { return false };
        self.failed = false;
        if !matches!(action, Action::Delete) { self.confirm = None; }
        match action {
            Action::Close => { drop(state); host.close_screen(); }
            Action::Select(id) => self.selected = Some(id),
            Action::Previous => self.page = self.page.saturating_sub(1),
            Action::Next => self.page = (self.page + 1).min(state.marks.len().div_ceil(self.geometry().1).max(1)-1),
            Action::Mute => state.muted = !state.muted,
            Action::Add => {
                self.selected = state.add(host, None);
                if self.selected.is_some() { self.page = (state.marks.len()-1) / self.geometry().1; }
                self.failed = self.selected.is_none();
            }
            Action::Track => {
                if let Some(id) = self.selected.filter(|id| state.marks.iter().any(|m| m.id == *id && m.visible)) {
                    state.tracked = if state.tracked == Some(id) { None } else { Some(id) };
                }
            }
            Action::Visible | Action::Color => {
                let selected = self.selected;
                if selected.is_some() {
                    self.failed = !state.change(|marks| {
                        let Some(m) = marks.iter_mut().find(|m| Some(m.id) == selected) else { return false };
                        if matches!(action, Action::Visible) { m.visible = !m.visible; } else { m.color = (m.color+1) % COLORS.len(); }
                        true
                    });
                }
            }
            Action::Delete => {
                if let Some(id) = self.selected {
                    if self.confirm == Some(id) {
                        self.failed = !state.change(|marks| { marks.retain(|m| m.id != id); true });
                        if !self.failed { self.selected = None; }
                        self.confirm = None;
                    } else { self.confirm = Some(id); }
                }
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touch_targets_fit_compact_landscape_and_page_controls_do_not_overlap() {
        let panel = Panel::new(Arc::new(Mutex::new(State::default())), [320.0, 130.0]);
        let (bounds, count) = panel.geometry();
        assert_eq!(count, 1);
        let cells = panel.cells(&State::default());
        assert_eq!(cells.len(), 9);
        for (i, cell) in cells.iter().enumerate() {
            let [x,y,w,h] = cell.rect;
            assert!(x >= bounds[0] && y >= bounds[1]);
            assert!(x+w <= bounds[0]+bounds[2] && y+h <= bounds[1]+bounds[3]);
            let point = [x+w*0.5,y+h*0.5];
            assert!(cells.iter().enumerate().all(|(j, other)| contains(other.rect, point) == (i == j)));
        }
    }
}

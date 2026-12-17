use mod_api::{ClientHost,DrawContext,GuiCanvas,GuiDrawError,Registrar,ScreenWidget,ScreenWidgets,SettingValue,Text};
use std::{sync::Arc,time::Instant};
use crate::{ID,SETTINGS,Shared,lock};
const TABS:[&str;8]=["Homes","Warps","Spawn","Kits","Teleport","World","Player","Settings"];
const ROW:f32=24.;
const BODY_Y:f32=63.;
fn visible_rows(height:f32)->usize{((height-BODY_Y-23.)/ROW).floor().max(0.) as usize}
const GOLD:u32=0xffffcc79;
const MUTED:u32=0xffb5c5df;
const LIGHT:u32=0xfff5f6ff;
const PANEL:u32=0xff192741;
const INK:u32=0xff0b1220;
const BUTTON:u32=0xff283a58;
pub(crate) const CHANNEL:&str="starling_essentials:menu_v1";
#[derive(Default)]
pub(crate) struct Snapshot{pub rows:[Vec<String>;4],pub values:Option<[f64;3]>,pub received:bool,pub next:Option<Instant>}
impl Snapshot {
    pub fn update(&mut self, bytes:&[u8]) {
        if bytes.len()>12_000{return;}
        let Ok(text)=std::str::from_utf8(bytes) else{return;};
        let mut rows:[Vec<String>;4]=Default::default();
        let mut values=None;
        for line in text.lines(){
            let Some((kind,name))=line.split_once(' ') else{return;};
            if kind=="S" {
                let nums:Vec<_>=name.split(' ').collect();
                let [a,b,c]=nums.as_slice() else{return;};
                let (Ok(a),Ok(b),Ok(c))=(a.parse::<f64>(),b.parse::<f64>(),c.parse::<f64>())else{return;};
                let settings=[a,b,c];
                if values.is_some() || !settings.into_iter().zip(SETTINGS).all(|(v,(_,_,min,max,_))|(min..=max).contains(&v)){return;}
                values=Some(settings);continue;
            }
            let i=match kind{"H"=>0,"W"=>1,"K"=>2,"T"=>3,_=>return};
            if !(if i==3{!name.is_empty()&&name.len()<=16&&name.bytes().all(|b|b.is_ascii_alphanumeric()||b==b'_')}else{crate::store::name(name)}) || rows[i].len()>=128 {return;}
            rows[i].push(name.to_owned());
        }
        self.rows=rows;self.values=values;self.received=true;
    }
}
pub(crate) fn register(r:&mut dyn Registrar){
    let _=r.register_config_screen(Arc::new(|_:&dyn ClientHost|true));
    r.payload_handlers().registrar("1").play_raw(mod_api::PayloadId(CHANNEL.into()),None);
}
pub(crate) fn mount(widgets:&mut dyn ScreenWidgets,[w,h]:[f32;2],shared:Arc<Shared>,in_world:bool){
    {let mut s=lock(&shared.snapshot);s.next=None;s.received=false;}
    widgets.add_widget(Box::new(Menu{rect:[0.,0.,w,h],shared,tab:if in_world{0}else{7},offset:0,pressed:None,confirm:None,status:String::new()}));
}
struct Menu{rect:[f32;4],shared:Arc<Shared>,tab:usize,offset:usize,pressed:Option<([f32;2],Option<Action>)>,confirm:Option<String>,status:String}
#[derive(Clone,PartialEq)]
enum Action { Send(String), Draft(String), Delete(String), Confirm, Cancel, Adjust(usize,f64), Close, Tab(usize), Page(bool) }
struct Row{label:String,right:Option<(&'static str,Action)>,main:Action}
fn send(line:&str)->Action{Action::Send(format!("/{line}"))}
fn draft(line:&str)->Action{Action::Draft(format!("/{line}"))}
fn row(label:impl Into<String>,main:Action)->Row{Row{label:label.into(),main,right:None}}
fn within([x,y,w,h]:[f32;4],[a,b]:[f32;2])->bool{a>=x&&b>=y&&a<x+w&&b<y+h}
impl Menu {
    fn rows(&self,host:&dyn ClientHost)->Vec<Row>{
        let snap=lock(&self.shared.snapshot);
        match self.tab {
            0|1|3=>{
                let (i,set,go,del,title)=match self.tab{0=>(0,"sethome ","home","delhome","New home"),1=>(1,"setwarp ","warp","delwarp","New warp"),_=>(2,"setkit ","kit","delkit","New kit")};
                let mut rows=vec![row(title,draft(set))];
                for n in &snap.rows[i]{rows.push(Row{label:n.clone(),main:send(&format!("{go} {n}")),right:Some(("Delete",Action::Delete(format!("/{del} {n}"))))});}
                rows
            },
            2=>vec![row("Go to spawn",send("spawn")),row("Set spawn here",send("setspawn"))],
            4=>{
                let mut rows:Vec<_>=snap.rows[3].iter().map(|n|Row{label:format!("Accept: {n}"),main:send(&format!("tpaccept {n}")),right:Some(("Deny",send(&format!("tpdeny {n}"))))}).collect();
                rows.extend([row("Request teleport",draft("tpa ")),row("Invite player here",draft("tpahere ")),row("Cancel my request",send("tpcancel")),row("Return to last point",send("back"))]);rows
            },
            5=>["day","noon","night","sun","rain","thunder"].into_iter().map(|s|row(s,send(s))).collect(),
            6=>[("Heal","heal"),("Feed","feed"),("Toggle flight","fly"),("Toggle god mode","god"),("Creative","gmc"),("Survival","gms"),("Adventure","gma"),("Spectator","gmsp")].into_iter().map(|(a,b)|row(a,send(b))).collect(),
            _=>SETTINGS.into_iter().enumerate().map(|(i,(_,label,_,_,default))|{
                let value=snap.values.map(|v|v[i]).or_else(||self.shared.settings[i].get().and_then(|k|host.setting_f64(*k).ok())).unwrap_or(default);
                let step=if i==2{1.}else{5.};
                Row{label:format!("{label}: {value:.0}  +"),main:Action::Adjust(i,step),right:Some(("−",Action::Adjust(i,-step)))}
            }).collect(),
        }
    }
    fn frame(&self)->[f32;4]{let w=(self.rect[2]-12.).min(520.);[(self.rect[2]-w)*0.5,4.,w,self.rect[3]-8.]}
    fn capacity(&self)->usize{visible_rows(self.frame()[3])}
    fn layout(&self,host:&dyn ClientHost)->Vec<([f32;4],String,Action,u32)>{
        let [x,y,w,h]=self.frame();let mut controls=vec![([x+w-58.,y+2.,58.,20.],"Done".into(),Action::Close,BUTTON)];
        let col=(w-6.)/4.;
        for (i,name) in TABS.into_iter().enumerate(){controls.push(([x+i.rem_euclid(4) as f32*col,y+22.+(i/4) as f32*19.,col-2.,18.],name.into(),Action::Tab(i),if i==self.tab{0xff3c5274}else{BUTTON}));}
        if let Some(command)=&self.confirm{
            controls.push(([x,y+BODY_Y,w*0.52,23.],format!("Delete {}?",command.split_once(' ').map_or("entry",|(_,name)|name)),Action::Confirm,0xff743843));
            controls.push(([x+w*0.55,y+BODY_Y,w*0.45,23.],"Cancel".into(),Action::Cancel,BUTTON));return controls;
        }
        let rows=self.rows(host);let capacity=self.capacity();let offset=self.offset.min(rows.len().saturating_sub(capacity));
        for (n,r) in rows.into_iter().skip(offset).take(capacity).enumerate(){
            let yy=y+BODY_Y+n as f32*ROW;let cut=if r.right.is_some(){59.}else{0.};
            controls.push(([x,yy,w-cut,ROW-2.],r.label,r.main,PANEL));
            if let Some((label,action))=r.right{controls.push(([x+w-56.,yy,56.,ROW-2.],label.into(),action,BUTTON));}
        }
        controls.push(([x,y+h-21.,43.,21.],"Prev".into(),Action::Page(false),BUTTON));
        controls.push(([x+w-43.,y+h-21.,43.,21.],"Next".into(),Action::Page(true),BUTTON));controls
    }
    fn activate(&mut self,host:&mut dyn ClientHost,a:Action){
        self.status.clear();
        match a {
            Action::Close=>host.mod_screen_close(ID),
            Action::Tab(i)=>{self.tab=i;self.offset=0;self.confirm=None;},
            Action::Page(next)=>{let n=self.capacity().max(1);self.offset=if next{self.offset.saturating_add(n).min(self.rows(host).len().saturating_sub(n))}else{self.offset.saturating_sub(n)};},
            Action::Draft(line)=>{if host.open_chat(&line).is_err(){self.status="Join a world first".into();}},
            Action::Send(line)=>self.send(host,&line),
            Action::Delete(line)=>self.confirm=Some(line),
            Action::Confirm=>{if let Some(line)=self.confirm.take(){self.send(host,&line);}},
            Action::Cancel=>self.confirm=None,
            Action::Adjust(i,delta)=>{
                let Some(&key)=self.shared.settings[i].get() else{return;};let (_,_,min,max,default)=SETTINGS[i];
                let current=lock(&self.shared.snapshot).values.map(|values|values[i]);
                if host.local_player().is_some(){
                    if let Some(current)=current {let v=(current+delta).clamp(min,max);self.send(host,&format!("/esssetting {i} {v:.0}"));}else{self.status="Waiting for server settings".into();}
                } else {
                    let v=(host.setting_f64(key).unwrap_or(default)+delta).clamp(min,max);
                    if host.set_setting(key,SettingValue::Range(v)).is_err(){self.status="Setting unavailable".into();}
                }
            },
        }
    }
    fn send(&mut self,host:&mut dyn ClientHost,line:&str){
        if host.send_chat(line).is_ok(){self.status="Sent · see chat for the result".into();lock(&self.shared.snapshot).next=None;}else{self.status="No active connection".into();}
    }
}
fn text(c:&mut dyn GuiCanvas,r:[f32;4],s:&str,color:u32)->Result<(),GuiDrawError>{
    c.scope(&[],Some(r),&mut |c| c.text(&Text::literal(s),[r[0]+4.,r[1]+(r[3]-9.)*0.5],color,true))
}
impl ScreenWidget for Menu {
    fn bounds(&self)->[f32;4]{self.rect}
    fn render(&mut self,host:&dyn ClientHost,draw:&mut dyn DrawContext,mouse:[f32;2],_:bool,_:bool,_:f32){
        let [x,y,w,h]=self.frame();let controls=self.layout(host);
        let snap=lock(&self.shared.snapshot);
        let hint=if !self.status.is_empty(){self.status.as_str()}else if self.confirm.is_some(){"This action cannot be undone"}else if host.local_player().is_none(){"Settings preview · join a world to use commands"}else if !snap.received {"Waiting for a server with Essentials…"}else{match self.tab{0 if snap.rows[0].is_empty()=>"No homes yet",1 if snap.rows[1].is_empty()=>"No warps yet",3 if snap.rows[2].is_empty()=>"No kits yet",4 if snap.rows[3].is_empty()=>"No incoming requests",7=>"Tap + or − to adjust · server changes require admin",_=>"Swipe to scroll"}};let hint=hint.to_owned();drop(snap);
        let _=draw.draw_gui(&mut |c|{
            c.fill_gradient(self.rect,0xff182541,INK)?;
            text(c,[x,y,w-62.,23.],"Starling Essentials",GOLD)?;
            text(c,[x+45.,y+h-20.,w-90.,20.],&hint,MUTED)?;
            for (r,label,_,color) in &controls {c.fill(*r,if within(*r,mouse){0xff416087}else{*color})?;text(c,*r,label,LIGHT)?;}
            Ok(())
        });
    }
    fn mouse_clicked(&mut self,host:&mut dyn ClientHost,at:[f32;2],button:i32,_:u32,_:bool)->bool{
        if button!=0{return false;}
        let hit=self.layout(host).into_iter().find(|(r,_,_,_)|within(*r,at)).map(|(_,_,a,_)|a);
        self.pressed=Some((at,hit));true
    }
    fn mouse_dragged(&mut self,_:&mut dyn ClientHost,_:[f32;2],button:i32,_:[f32;2],_:u32)->bool{button==0&&self.pressed.is_some()}
    fn mouse_released(&mut self,host:&mut dyn ClientHost,at:[f32;2],button:i32,_:u32)->bool{
        if button!=0{return false;}let Some((start,pressed))=self.pressed.take()else{return false;};
        let dy=at[1]-start[1];if dy.abs()>8. {self.scroll(host,(-dy/ROW).round() as isize);return true;}
        if let Some(action)=pressed && self.layout(host).into_iter().any(|(r,_,a,_)|a==action&&within(r,start)&&within(r,at)){self.activate(host,action);}
        true
    }
    fn mouse_scrolled(&mut self,host:&mut dyn ClientHost,_:[f32;2],scroll:[f64;2],_:u32)->bool{self.scroll(host,-scroll[1].signum() as isize);true}
}
impl Menu {fn scroll(&mut self,host:&dyn ClientHost,delta:isize){if self.confirm.is_none(){self.offset=self.offset.saturating_add_signed(delta).min(self.rows(host).len().saturating_sub(self.capacity()));}}}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]fn compact_phone_still_has_a_row(){
        for h in [123.,130.,180.,200.] {assert!(visible_rows(h-8.)>=1);}
        assert_eq!(visible_rows(50.),0);
    }
    #[test]fn snapshot_rejects_command_text_and_partial_updates(){
        let mut snap=Snapshot::default();snap.update(b"H base\nT Alex_1\nS 30 60 5\n");
        assert_eq!(snap.rows[0],["base"]);assert_eq!(snap.values,Some([30.,60.,5.]));
        snap.update(b"H other\nT @a\n");assert_eq!(snap.rows[0],["base"]);
    }
}

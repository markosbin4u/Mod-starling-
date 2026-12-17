//! Starling v0.9.3 native mod. All gameplay decisions are server-authoritative.
#![deny(unsafe_code)]
mod store;
mod menu;
use mod_api::{Flow, ClientHost, ClientPacketEvent, ClientPlayerLoggingOutEvent, ClientTickPreEvent, PlayerLoggedOutEvent, Command, CommandArgumentValue as Arg, CommandInvocation, CommandSource, Hooks, ItemStack, LivingDeathEvent, PermissionLevel, PlayerRef, RegisterClientCommandsEvent, RegisterCommandsEvent, Registrar, RegistrationContext, ScreenInitPostEvent, ServerAboutToStartEvent, ServerHost, SettingKey, SettingSpec, Text};
use std::{collections::BTreeMap, path::PathBuf, sync::{Arc,Mutex,OnceLock}, time::{Duration,Instant,SystemTime,UNIX_EPOCH}};
use store::{Data,Point};
const ID:&str="starling_essentials";
const SETTINGS:[(&str,&str,f64,f64,f64);3]=[("timeout","Request timeout (seconds)",10.,120.,30.),("kit_wait","Kit cooldown (seconds)",0.,3600.,60.),("home_limit","Homes per player",1.,32.,5.)];
type ResultText<T> = Result<T,Box<Text>>;
fn err(s:impl Into<String>)->Box<Text> {Box::new(Text::literal(s.into()))}
fn require(test:bool,s:&str)->ResultText<()> { if test {Ok(())} else {Err(err(s))} }
fn lock<T>(m:&Mutex<T>)->std::sync::MutexGuard<'_,T>{m.lock().unwrap_or_else(|e|e.into_inner())}
#[derive(Clone,Copy)]
struct Request{ from:u128,to:u128,here:bool,until:Instant }
impl Request { fn active(self, now:Instant)->bool {now<self.until} }
#[derive(Default)]
struct Session{ back:BTreeMap<u128,Point>, requests:Vec<Request>, last_menu:BTreeMap<u128,Instant> }
#[derive(Default)]
struct Shared { session:Mutex<Session>, settings:[OnceLock<SettingKey>;3], snapshot:Mutex<menu::Snapshot> }
#[derive(Default)]
pub struct Essentials { shared:Arc<Shared> }

const COMMANDS:&[(&str,&str,bool)]=&[
 ("sethome [name:word]","sethome",false),("home [name:word]","home",false),("delhome [name:word]","delhome",false),("homes","homes",false),
 ("setwarp <name:word>","setwarp",true),("warp <name:word>","warp",false),("delwarp <name:word>","delwarp",true),("warps","warps",false),
 ("setspawn","setspawn",true),("spawn","spawn",false),("back","back",false),
 ("tpa <player:player>","tpa",false),("tpahere <player:player>","tpahere",false),("tpaccept [player:player]","tpaccept",false),("tpdeny [player:player]","tpdeny",false),("tpcancel [player:player]","tpcancel",false),("tprequests","tprequests",false),
 ("kit [name:word]","kit",false),("kits","kits",false),("setkit <name:word> <item:id> <count:integer(1,64)>","setkit",true),("delkit <name:word>","delkit",true),
 ("heal [player:player]","heal",true),("feed [player:player]","feed",true),("fly [player:player]","fly",true),("god [player:player]","god",true),
 ("day","day",true),("noon","noon",true),("night","night",true),("sun","sun",true),("rain","rain",true),("thunder","thunder",true),
 ("gm <mode:word>","gm",true),("gmc","gmc",true),("gms","gms",true),("gma","gma",true),("gmsp","gmsp",true),
 ("essdata","essdata",false),
 ("esssetting <which:integer(0,2)> <value:integer(0,3600)>","esssetting",true),
];
#[mod_api::sunrise_mod]
impl Hooks for Essentials {
    fn register(&self,r:&mut dyn Registrar,_:&RegistrationContext){
        for ((id,_,min,max,default),slot) in SETTINGS.into_iter().zip(&self.shared.settings){
            if let Ok(key)=r.register_setting(SettingSpec::range(id,format!("{ID}.settings.{id}"),min,max,1.,default)){let _=slot.set(key);}
        }
        menu::register(r);
    }
    fn register_commands(&self,_:&mut dyn ServerHost,ev:&mut RegisterCommandsEvent<'_>){
        for &(usage,action,admin) in COMMANDS {
            let shared=Arc::clone(&self.shared);
            // The dynamic check also admits the integrated-world owner with cheats off.
            ev.commands.push(Command::new(usage).executes(move |host,source,cmd| execute(&shared,host,source,cmd,action,admin)));
        }
    }
    fn register_client_commands(&self,_:&mut dyn ClientHost,ev:&mut RegisterClientCommandsEvent<'_>){
        for name in ["essentials","ess"] {ev.commands.push(Command::new(name).executes_client(|host,_|Some(i32::from(host.mod_screen_open(ID)))));}
    }
    fn screen_init_post(&self,host:&dyn ClientHost,ev:&mut ScreenInitPostEvent<'_>){
        if ev.screen.mod_screen==Some(ID){menu::mount(ev.widgets,[ev.screen.rect[2],ev.screen.rect[3]],Arc::clone(&self.shared),host.local_player().is_some());}
    }
    fn client_packet(&self,_:&mut dyn ClientHost,ev:&mut ClientPacketEvent<'_>){
        if let Some(p)=&ev.packet.custom_payload && p.channel==menu::CHANNEL {lock(&self.shared.snapshot).update(p.data);}
    }
    fn client_player_logging_out(&self,_:&mut dyn ClientHost,_:&mut ClientPlayerLoggingOutEvent){*lock(&self.shared.snapshot)=menu::Snapshot::default();}
    fn client_tick_pre(&self,host:&mut dyn ClientHost,_:&mut ClientTickPreEvent){
        if host.mod_screen()!=Some(ID)||host.local_player().is_none(){return;}
        let mut snap=lock(&self.shared.snapshot);let now=Instant::now();
        if snap.next.is_some_and(|time|now<time){return;}
        snap.next=Some(now+Duration::from_secs(if snap.received{3}else{60}));drop(snap);
        let _=host.send_chat("/essdata");
    }
    fn player_logged_out(&self,_:&mut dyn ServerHost,ev:&mut PlayerLoggedOutEvent<'_>){
        let mut s=lock(&self.shared.session);s.requests.retain(|r|r.from!=ev.player&&r.to!=ev.player);s.last_menu.remove(&ev.player);
    }
    fn server_about_to_start(&self,_:&mut dyn ServerHost,_:&mut ServerAboutToStartEvent){*lock(&self.shared.session)=Session::default();}
    fn living_death(&self,host:&mut dyn ServerHost,ev:&mut LivingDeathEvent<'_>)->Flow{
        if ev.kind!="minecraft:player" || ev.cancelled {return Flow::Continue;}
        if let Some(entity)=host.entity(ev.entity) && let Some(uuid)=entity.uuid(host) && let Ok(point)=position(host,entity){lock(&self.shared.session).back.insert(uuid,point);}
        Flow::Continue
    }
}
fn position(host:&dyn ServerHost,entity:mod_api::EntityRef)->ResultText<Point>{
    let pos=entity.position(host).ok_or_else(||err("Position unavailable"))?;
    let dim=entity.level(host).and_then(|l|l.dimension().id(host)).ok_or_else(||err("Dimension unavailable"))?;
    require(store::resource(dim)&&pos.iter().all(|v|v.is_finite()&&v.abs()<=30_000_000.),"Position is out of bounds")?;
    Ok(Point{dim:dim.into(),pos})
}
fn travel(shared:&Shared,host:&mut dyn ServerHost,player:PlayerRef,to:&Point)->ResultText<()> {
    let from=position(host,player.entity())?;
    require(player.entity().teleport_to_level(host,&to.dim,to.pos,None),"Teleport refused by the world")?;
    lock(&shared.session).back.insert(player.uuid(),from);Ok(())
}
fn tell(host:&mut dyn ServerHost,p:PlayerRef,line:impl Into<String>){let _=p.tell(host,Text::literal(line.into()));}
fn path(host:&dyn ServerHost)->ResultText<PathBuf>{Ok(host.world_dir().ok_or_else(||err("World storage unavailable"))?.join("sunrise-mod-data").join(ID).join("data-v1.txt"))}
fn string<'a>(cmd:&'a CommandInvocation,k:&str)->Option<&'a str>{match cmd.argument(k){Some(Arg::String(s))=>Some(s),_=>None}}
fn player_arg(cmd:&CommandInvocation)->Option<PlayerRef>{match cmd.argument("player"){Some(Arg::Player(p))=>Some(*p),_=>None}}
fn integer(cmd:&CommandInvocation,k:&str)->ResultText<i32>{match cmd.argument(k){Some(Arg::Integer(n))=>Ok(*n),_=>Err(err("Missing value"))}}
fn setting(shared:&Shared,host:&dyn ServerHost,i:usize)->u64{shared.settings[i].get().and_then(|k|host.setting_f64(*k).ok()).unwrap_or(SETTINGS[i].4) as u64}
fn persist(path:&std::path::Path,d:&Data)->ResultText<()>{store::save(path,d).map_err(|e|err(format!("Could not save Essentials data: {e}")))}
fn listing(host:&mut dyn ServerHost,p:PlayerRef,label:&str,names:impl Iterator<Item=String>){let lines:Vec<_>=names.take(128).collect(); if lines.is_empty(){tell(host,p,format!("{label}: none"));}else{for chunk in lines.chunks(8){tell(host,p,format!("{label}: {}",chunk.join(", ")));}}}
fn execute(shared:&Shared,host:&mut dyn ServerHost,source:&CommandSource,cmd:&CommandInvocation,action:&str,admin:bool)->ResultText<i32>{
    let &CommandSource::Player{player,..}=source else{return Err(err("This Essentials command requires a player"));};
    let permission=PermissionLevel::from_level(i32::from(player.permission_level(host).unwrap_or(0))).min(source.permission());
    require(!admin||permission>=PermissionLevel::Gamemasters||player.is_singleplayer_owner(host),"Only the world owner or a level-2 operator can use this command")?;
    let uuid=player.uuid();
    if action=="essdata" {return snapshot(shared,host,player);}
    if action.starts_with("tp") {return requests(shared,host,player,cmd,action);}
    if action=="back" {
        let dest=lock(&shared.session).back.get(&uuid).cloned().ok_or_else(||err("No return point yet"))?;
        travel(shared,host,player,&dest)?;return Ok(1);
    }
    if action=="esssetting" {
        let i=integer(cmd,"which")? as usize; let value=f64::from(integer(cmd,"value")?);
        let spec=SETTINGS.get(i).ok_or_else(||err("Unknown setting"))?;
        require((spec.2..=spec.3).contains(&value),"Value out of range")?;
        host.set_setting(*shared.settings[i].get().ok_or_else(||err("Settings unavailable"))?,mod_api::SettingValue::Range(value)).map_err(|_|err("Setting refused"))?;
        tell(host,player,"Setting saved on server");return Ok(1);
    }
    let vanilla=match action {
        "day"=>Some("time set day"),"noon"=>Some("time set noon"),"night"=>Some("time set night"),
        "sun"=>Some("weather clear"),"rain"=>Some("weather rain"),"thunder"=>Some("weather thunder"),
        "gmc"=>Some("gamemode creative"),"gms"=>Some("gamemode survival"),"gma"=>Some("gamemode adventure"),"gmsp"=>Some("gamemode spectator"),
        "gm"=>Some(match string(cmd,"mode"){Some("creative"|"1"|"c")=>"gamemode creative",Some("survival"|"0"|"s")=>"gamemode survival",Some("adventure"|"2"|"a")=>"gamemode adventure",Some("spectator"|"3"|"sp")=>"gamemode spectator",_=>return Err(err("Choose survival, creative, adventure or spectator"))}),_=>None,
    };
    if let Some(line)=vanilla {
        let result=player.entity().run_command_with_output(host,line,permission,false);
        if result.success{return Ok(1);}
        if result.feedback.is_empty(){return Err(err("The game refused this command"));}return Ok(0);
    }
    if matches!(action,"heal"|"feed"|"fly"|"god"){
        let p=player_arg(cmd).unwrap_or(player);
        let success=match action {
            "heal"=>{let living=host.living(p.entity()).ok_or_else(||err("Player unavailable"))?;let max=living.max_health(host).ok_or_else(||err("Health unavailable"))?;living.set_health(host,max)},
            "feed"=>p.set_food_level(host,20)&&p.set_saturation(host,20.)&&p.set_exhaustion(host,0.),
            _=>{let mut abilities=p.abilities(host).ok_or_else(||err("Abilities unavailable"))?;
                if action=="fly" {abilities.may_fly = !abilities.may_fly;if !abilities.may_fly {abilities.flying=false;}}else{abilities.invulnerable = !abilities.invulnerable;} p.set_abilities(host,abilities)},
        };
        require(success,"Player action refused")?;tell(host,player,"Player updated");return Ok(1);
    }
    let file=path(host)?;let mut d=store::load(&file).map_err(|e|err(format!("Could not read Essentials data: {e}")))?;
    let named=string(cmd,"name");let name=named.unwrap_or("home");require(store::name(name),"Use 1–24 lowercase letters, digits, underscores or hyphens")?;
    let key=(uuid,name.to_owned());
    match action {
        "homes"=>{listing(host,player,"Homes",d.homes.keys().filter(|(u,_)|*u==uuid).map(|(_,n)|n.clone()));return Ok(1);},
        "warps"=>{listing(host,player,"Warps",d.warps.keys().cloned());return Ok(1);},
        "kits"|"kit" if named.is_none()=>{listing(host,player,"Kits",d.kits.keys().cloned());return Ok(1);},
        "sethome"=>{require(store::room(d.homes.keys().filter(|(u,_)|*u==uuid).count(),setting(shared,host,2) as usize,d.homes.contains_key(&key)),"Home limit reached")?;d.homes.insert(key,position(host,player.entity())?);},
        "delhome"=>require(d.homes.remove(&key).is_some(),"Home not found")?,
        "setwarp"=>{d.warps.insert(name.into(),position(host,player.entity())?);},
        "delwarp"=>require(d.warps.remove(name).is_some(),"Warp not found")?,
        "setspawn"=>d.spawn=Some(position(host,player.entity())?),
        "home"|"warp"|"spawn"=>{
            let to=match action{"home"=>d.homes.get(&key),"warp"=>d.warps.get(name),_=>d.spawn.as_ref()}.ok_or_else(||err("Destination not set"))?;
            travel(shared,host,player,to)?;return Ok(1);
        },
        "setkit"=>{
            let Some(Arg::Id(id))=cmd.argument("item") else{return Err(err("Missing item id"));};
            let id=id.to_string();require(store::resource(&id),"Invalid item id")?;
            stack(host,&id,1)?;d.kits.insert(name.into(),(id,integer(cmd,"count")? as u32));
        },
        "delkit"=>{require(d.kits.remove(name).is_some(),"Kit not found")?;d.cooldown.retain(|(_,n),_|n!=name);},
        "kit"=>{
            let (id,count)=d.kits.get(name).ok_or_else(||err("Kit not found"))?;
            let now=SystemTime::now().duration_since(UNIX_EPOCH).map_err(|_|err("System clock unavailable"))?.as_secs();
            let wait=setting(shared,host,1);let left=d.cooldown.get(&key).map_or(0,|t|store::remaining(*t,now,wait));
            if left!=0{return Err(err(format!("Try again in {left}s")));}
            let stack=stack(host,id,*count)?;
            let old=d.cooldown.insert(key.clone(),now);persist(&file,&d)?;
            match player.give_stack(host,stack) {
                Ok(None)=>{},
                Ok(Some(_))=>{tell(host,player,"Part of the kit could not fit; cooldown still applies");return Ok(1);},
                Err(_)=>{
                    if let Some(old)=old {d.cooldown.insert(key,old);}else{d.cooldown.remove(&key);}persist(&file,&d)?;
                    return Err(err("Inventory refused the kit"));
                },
            }
            tell(host,player,format!("Received kit {name}"));return Ok(1);
        },
        _=>return Err(err("Unknown Essentials command")),
    }
    persist(&file,&d)?;tell(host,player,"Saved");Ok(1)
}
fn snapshot(shared:&Shared,host:&mut dyn ServerHost,p:PlayerRef)->ResultText<i32>{
    use std::fmt::Write as _;
    let now=Instant::now();
    {
        let mut session=lock(&shared.session);
        if session.last_menu.get(&p.uuid()).is_some_and(|t| now.duration_since(*t)<Duration::from_millis(500)){return Ok(0);}
        session.last_menu.insert(p.uuid(),now);
    }
    let data=store::load(&path(host)?).map_err(|_|err("Could not read Essentials data"))?;
    let mut text=String::new();
    for (tag,names) in [("H",data.homes.keys().filter(|(u,_)|*u==p.uuid()).map(|(_,n)|n).take(128).collect::<Vec<_>>()),("W",data.warps.keys().take(128).collect()),("K",data.kits.keys().take(128).collect())]{
        for n in names {let _=writeln!(text,"{tag} {n}");}
    }
    let senders:Vec<_>=lock(&shared.session).requests.iter().filter(|r|r.active(now)&&r.to==p.uuid()).map(|r|r.from).take(128).collect();
    for id in senders {if let Some(name)=host.player(id).and_then(|p|p.name(host)){let _=writeln!(text,"T {name}");}}
    let _=writeln!(text,"S {} {} {}",setting(shared,host,0),setting(shared,host,1),setting(shared,host,2));
    let _=p.send_payload(host,&mod_api::PayloadId(menu::CHANNEL.into()),mod_api::PayloadBytes(text.into_bytes()));
    Ok(1)
}
fn stack(host:&dyn ServerHost,id:&str,count:u32)->ResultText<ItemStack>{
    let id=mod_api::Identifier::parse(id).map_err(|_|err("Invalid item id"))?;let item=host.item_key(&id).ok_or_else(||err("Item not found in the registry"))?;
    ItemStack::new(item,count).ok_or_else(||err("Invalid stack"))
}
fn requests(shared:&Shared,host:&mut dyn ServerHost,p:PlayerRef,cmd:&CommandInvocation,action:&str)->ResultText<i32>{
    let me=p.uuid();let other=player_arg(cmd);let now=Instant::now();
    let mut session=lock(&shared.session);session.requests.retain(|r|r.active(now));
    if action=="tprequests" {
        let ids:Vec<_>=session.requests.iter().filter(|r|r.to==me).map(|r|r.from).collect();drop(session);
        let names:Vec<_>=ids.into_iter().filter_map(|u|host.player(u)).filter_map(|p|p.name(host).map(str::to_owned)).collect();
        listing(host,p,"Incoming requests",names.into_iter());return Ok(1);
    }
    if matches!(action,"tpa"|"tpahere") {
        let recipient=other.ok_or_else(||err("Choose another online player"))?;let to=recipient.uuid();
        require(me!=to,"Choose another online player")?;
        require(!session.requests.iter().any(|r|r.from==me),"You already have an outgoing request; cancel it first")?;
        require(session.requests.len()<256,"Too many active requests")?;
        let ttl=setting(shared,host,0);session.requests.push(Request{from:me,to,here:action=="tpahere",until:now+Duration::from_secs(ttl)});drop(session);
        let name=p.name(host).unwrap_or("Unknown player").to_owned();
        tell(host,recipient,format!("{name} {}. /tpaccept {name} or /tpdeny {name} ({ttl}s)",if action=="tpa"{"wants to teleport to you"}else{"asks you to teleport to them"}));tell(host,p,"Teleport request sent");return Ok(1);
    }
    let cancel=action=="tpcancel";
    let mut matches=session.requests.iter().enumerate().filter(|(_,r)|if cancel{r.from==me&&other.is_none_or(|p|p.uuid()==r.to)}else{r.to==me&&other.is_none_or(|p|p.uuid()==r.from)});
    let (index,_)=matches.next().ok_or_else(||err("No matching active teleport request"))?;
    require(matches.next().is_none(),"More than one request; specify the player")?;
    let req=session.requests.remove(index);drop(session);
    let peer=host.player(if cancel{req.to}else{req.from});
    if action=="tpaccept" {
        let sender=peer.ok_or_else(||err("The sender is no longer online"))?;
        let (moving,target)=if req.here {(p,sender)}else{(sender,p)};
        let to=position(host,target.entity())?;travel(shared,host,moving,&to)?;
    }
    let line=match action{"tpaccept"=>"Teleport accepted","tpdeny"=>"Teleport denied",_=>"Teleport request canceled"};
    if let Some(peer)=peer{tell(host,peer,line);}tell(host,p,line);Ok(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]fn expires_at_deadline(){let now=Instant::now();let r=Request{from:1,to:2,here:false,until:now+Duration::from_secs(2)};assert!(r.active(now));assert!(!r.active(r.until));}
}

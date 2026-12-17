use std::{collections::BTreeMap, fs::{self,File}, io::{self,Read,Write}, path::Path};

const MAX_BYTES: u64 = 2 * 1024 * 1024;
pub const MAX_ROWS: usize = 8192;
pub fn name(s: &str) -> bool {
    !s.is_empty() && s.len() <= 24 && s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"_-".contains(&b))
}
pub fn resource(s: &str) -> bool {
    s.len() <= 128 && s.split_once(':').is_some_and(|(a,b)| !a.is_empty() && !b.is_empty() && s.bytes().filter(|x| *x == b':').count() == 1 && s.bytes().all(|x| x.is_ascii_lowercase() || x.is_ascii_digit() || b"_-./:".contains(&x)))
}
#[derive(Debug,Clone,PartialEq)]
pub struct Point { pub dim:String, pub pos:[f64;3] }
impl Point {
    pub fn parse(dim:&str, x:&str,y:&str,z:&str) -> Option<Self> {
        let pos=[x.parse::<f64>().ok()?,y.parse::<f64>().ok()?,z.parse::<f64>().ok()?];
        (resource(dim) && pos.iter().all(|v| v.is_finite() && v.abs() <= 30_000_000.0)).then(||Self {dim:dim.into(),pos})
    }
}
#[derive(Debug,Clone,Default,PartialEq)]
pub struct Data {
    pub homes:BTreeMap<(u128,String),Point>, pub warps:BTreeMap<String,Point>, pub spawn:Option<Point>,
    pub kits:BTreeMap<String,(String,u32)>, pub cooldown:BTreeMap<(u128,String),u64>,
}
impl Data {
    pub fn count(&self)->usize { self.homes.len()+self.warps.len()+self.kits.len()+self.cooldown.len()+usize::from(self.spawn.is_some()) }
    pub fn encode(&self) -> String {
        let mut s=String::from("ESSENTIALS1\n");
        let point=|p:&Point|format!("{}\t{}\t{}\t{}",p.dim,p.pos[0],p.pos[1],p.pos[2]);
        for ((u,n),p) in &self.homes {s.push_str(&format!("H\t{u}\t{n}\t{}\n",point(p)));}
        for (n,p) in &self.warps {s.push_str(&format!("W\t{n}\t{}\n",point(p)));}
        if let Some(p)=&self.spawn {s.push_str(&format!("S\t{}\n",point(p)));}
        for (n,(id,c)) in &self.kits {s.push_str(&format!("K\t{n}\t{id}\t{c}\n"));}
        for ((u,n),t) in &self.cooldown {s.push_str(&format!("C\t{u}\t{n}\t{t}\n"));}
        s
    }
    pub fn decode(s:&str)->Option<Self> {
        let mut lines=s.lines(); if lines.next()? != "ESSENTIALS1" {return None;}
        let mut d=Self::default();
        for l in lines {
            if d.count()>=MAX_ROWS {return None;}
            let p:Vec<_>=l.splitn(8,'\t').collect();
            let duplicate=match p.as_slice() {
                ["H",u,n,dim,x,y,z] if name(n)=>d.homes.insert((u.parse().ok()?,(*n).into()),Point::parse(dim,x,y,z)?).is_some(),
                ["W",n,dim,x,y,z] if name(n)=>d.warps.insert((*n).into(),Point::parse(dim,x,y,z)?).is_some(),
                ["S",dim,x,y,z]=>d.spawn.replace(Point::parse(dim,x,y,z)?).is_some(),
                ["K",n,id,c] if name(n) && resource(id)=>{ let c=c.parse().ok()?; if !(1..=64).contains(&c){return None;} d.kits.insert((*n).into(),((*id).into(),c)).is_some() },
                ["C",u,n,t] if name(n)=>d.cooldown.insert((u.parse().ok()?,(*n).into()),t.parse().ok()?).is_some(),
                _=>return None,
            };
            if duplicate {return None;}
        }
        Some(d)
    }
}
pub fn load(path:&Path)->io::Result<Data> {
    let file=match File::open(path) {Ok(f)=>f,Err(e) if e.kind()==io::ErrorKind::NotFound=>return Ok(Data::default()),Err(e)=>return Err(e)};
    let mut text=String::new(); file.take(MAX_BYTES+1).read_to_string(&mut text)?;
    if text.len() as u64<=MAX_BYTES && let Some(data)=Data::decode(&text) {return Ok(data);}
    Err(io::Error::new(io::ErrorKind::InvalidData,"Invalid Essentials data; original left untouched"))
}
pub fn save(path:&Path,d:&Data)->io::Result<()> {
    let s=d.encode(); if d.count()>MAX_ROWS || s.len() as u64>MAX_BYTES {return Err(io::Error::other("Essentials storage limit reached"));}
    fs::create_dir_all(path.parent().ok_or_else(||io::Error::other("Missing parent"))?)?;
    let temp=path.with_extension("tmp");
    let mut file=File::create(&temp)?; file.write_all(s.as_bytes())?; file.sync_all()?; drop(file);
    fs::rename(temp,path)
}
pub fn remaining(last:u64,now:u64,seconds:u64)->u64 { last.saturating_add(seconds).saturating_sub(now) }
pub fn room(count:usize, limit:usize, replacing:bool)->bool { replacing || count<limit }
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn names_limits(){assert!(name("my-base_2"));assert!(!name("../base"));assert!(!name(&"a".repeat(25)));assert!(!room(5,5,false));assert!(room(5,5,true));}
    #[test] fn round_trip(){let mut d=Data::default();let p=Point::parse("minecraft:overworld","1.25","65","-3").unwrap();d.homes.insert((1,"home".into()),p.clone());d.warps.insert("hub".into(),p.clone());d.spawn=Some(p);d.kits.insert("start".into(),("minecraft:bread".into(),2));d.cooldown.insert((1,"start".into()),100);assert_eq!(Data::decode(&d.encode()),Some(d));assert!(Data::decode("ESSENTIALS1\nS\tminecraft:overworld\tNaN\t0\t0\n").is_none());}
    #[test] fn file_round_trip_and_bad_data_are_distinct(){
        let dir=std::env::temp_dir().join(format!("essentials-storage-test-{}",std::process::id()));
        let path=dir.join("data-v1.txt");
        let mut d=Data::default();d.kits.insert("starter".into(),("minecraft:bread".into(),8));
        save(&path,&d).unwrap();assert_eq!(load(&path).unwrap(),d);assert!(!path.with_extension("tmp").exists());
        fs::write(&path,"invalid header").unwrap();assert_eq!(load(&path).unwrap_err().kind(),io::ErrorKind::InvalidData);
        assert_eq!(fs::read_to_string(&path).unwrap(),"invalid header");fs::remove_dir_all(dir).unwrap();
    }
    #[test] fn cooldown(){assert_eq!(remaining(100,109,10),1);assert_eq!(remaining(100,110,10),0);}
}

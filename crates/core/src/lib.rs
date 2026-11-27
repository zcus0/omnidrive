pub mod analyzer;
pub mod cloud;
pub mod cluster;
pub mod drive;
pub mod explorer;
pub mod fsutil;
pub mod license;
pub mod logging;
pub mod mount;
pub mod pool;
pub mod scanner;
pub mod scheduler;
pub mod sources;
pub mod store;
pub mod sync;
pub mod tools;
pub mod winfsp;
use std::fmt;
#[derive(Debug)]
pub enum OmniError{ Io(std::io::Error), NotImplemented(String), NotFound(String), Invalid(String), Crypto(String), External(String) }
impl fmt::Display for OmniError{ fn fmt(&self,f:&mut fmt::Formatter)->fmt::Result{ match self{ Self::Io(e)=>write!(f,"io: {e}"), Self::NotImplemented(m)=>write!(f,"not implemented: {m}"), Self::NotFound(m)=>write!(f,"not found: {m}"), Self::Invalid(m)=>write!(f,"invalid: {m}"), Self::Crypto(m)=>write!(f,"crypto: {m}"), Self::External(m)=>write!(f,"external: {m}") } } }
impl std::error::Error for OmniError{}
impl From<std::io::Error> for OmniError{ fn from(e:std::io::Error)->Self{Self::Io(e)} }
impl From<serde_json::Error> for OmniError{ fn from(e:serde_json::Error)->Self{Self::Invalid(e.to_string())} }
pub type Result<T>=std::result::Result<T,OmniError>;
/// Simple glob: supports trailing *.ext, prefix*, and * wildcard contains.
pub fn glob_match(pat:&str, name:&str)->bool{
  if pat=="*"||pat=="*.*"{return true;}
  if let Some(suf)=pat.strip_prefix("*."){return name.ends_with(&format!(".{suf}"));}
  if let Some(pre)=pat.strip_suffix('*'){return name.starts_with(pre);}
  if let Some(mid)=pat.strip_prefix('*'){return name.contains(mid.trim_end_matches('*'));}
  pat==name
}
pub fn hex_encode(b:&[u8])->String{ b.iter().map(|x|format!("{x:02x}")).collect() }
/// Unix timestamp of an RFC3339 time ("2017-05-31T16:15:57.034468261Z").
/// Cloud listings give times in that format, the analyzer needs plain seconds.
pub fn rfc3339_to_unix(s:&str)->Option<u64>{
  let (date,time)=s.split_once('T')?;
  let mut d=date.split('-');
  let (y,mo,day)=(d.next()?.parse::<i64>().ok()?,d.next()?.parse::<i64>().ok()?,d.next()?.parse::<i64>().ok()?);
  let (mut t,mut off)=(time,0i64);
  if t.ends_with('Z'){ t=&t[..t.len()-1]; }
  else if let Some(i)=t.find(['+','-']){ let (a,b)=t.split_at(i); off=offset_secs(&b[1..])?; t=a; }
  let mut p=t.split(':');
  let (h,mi)=(p.next()?.parse::<i64>().ok()?,p.next()?.parse::<i64>().ok()?);
  let sec=p.next().unwrap_or("0").split('.').next().unwrap_or("0").parse::<i64>().ok()?;
  let secs=days_from_civil(y,mo,day)*86400+h*3600+mi*60+sec-off;
  if secs<0{ None } else { Some(secs as u64) }
}
fn offset_secs(s:&str)->Option<i64>{ let mut p=s.split(':'); let h:i64=p.next()?.parse().ok()?; let m:i64=p.next().unwrap_or("0").parse().ok()?; Some(h*3600+m*60) }
/// Days since 1970-01-01 for a civil date (inverse of `scheduler::civil_from_days`).
fn days_from_civil(y:i64,m:i64,d:i64)->i64{
  let y=if m<=2{y-1}else{y};
  let era=if y>=0{y}else{y-399}/400;
  let yoe=y-era*400;
  let doy=(153*(if m>2{m-3}else{m+9})+2)/5+d-1;
  let doe=yoe*365+yoe/4-yoe/100+doy;
  era*146097+doe-719468
}
pub fn walk_files(root:&std::path::Path)->Vec<std::path::PathBuf>{ let mut out=Vec::new(); let mut st=vec![root.to_path_buf()]; while let Some(p)=st.pop(){ if let Ok(rd)=std::fs::read_dir(&p){ for e in rd.flatten(){ let q=e.path(); if q.is_dir(){st.push(q);} else {out.push(q);} } } } out.sort(); out }

#[cfg(test)] mod tests{
  use super::*;
  #[test] fn rfc3339_parsing(){
    assert_eq!(rfc3339_to_unix("1970-01-01T00:00:00Z"), Some(0));
    assert_eq!(rfc3339_to_unix("2000-01-01T00:00:00Z"), Some(946684800));
    // fractions are dropped
    assert_eq!(rfc3339_to_unix("2024-05-31T16:15:57.034468261Z"), rfc3339_to_unix("2024-05-31T16:15:57Z"));
    // offsets are applied
    assert_eq!(rfc3339_to_unix("2024-05-31T18:15:57+02:00"), rfc3339_to_unix("2024-05-31T16:15:57Z"));
    assert_eq!(rfc3339_to_unix("2024-05-31T16:15:57Z"), rfc3339_to_unix("2024-05-30T16:15:57Z").map(|x| x+86400));
    assert_eq!(rfc3339_to_unix("not a date"), None);
  }
}

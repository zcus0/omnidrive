pub mod analyzer; pub mod cloud; pub mod cluster; pub mod license; pub mod logging; pub mod mount; pub mod pool; pub mod scanner; pub mod scheduler; pub mod sync;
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
pub fn walk_files(root:&std::path::Path)->Vec<std::path::PathBuf>{ let mut out=Vec::new(); let mut st=vec![root.to_path_buf()]; while let Some(p)=st.pop(){ if let Ok(rd)=std::fs::read_dir(&p){ for e in rd.flatten(){ let q=e.path(); if q.is_dir(){st.push(q);} else {out.push(q);} } } } out.sort(); out }

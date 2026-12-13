//! FTP and FTPS: the control connection, passive data connections, and the two
//! listing formats servers actually emit (UNIX `ls -l` and MLSD).

use crate::http::Client;
use omni_core::job::Cancel;
use omni_core::{Error, Result};
use omni_vfs::{BackendKind, BackendFactory, Build, Caps, Entry, Field, Vfs};
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::sync::Arc;

pub struct FtpFactory;

impl BackendFactory for FtpFactory {
    fn kind(&self) -> BackendKind {
        BackendKind::Ftp
    }

    fn fields(&self) -> Vec<Field> {
        vec![
            Field::text("host", "Host").required(),
            {
                let mut f = Field::text("port", "Port");
                f.kind = omni_vfs::FieldKind::Number;
                f.default = Some("21".into());
                f
            },
            Field::text("username", "Username").default("anonymous"),
            Field::text("password", "Password").secret(),
            Field::text("root", "Start folder").default("/"),
        ]
    }

    fn build(&self, b: &Build) -> Result<Arc<dyn Vfs>> {
        let host = b.config.required("host")?.to_string();
        let port = b.config.u64_opt("port").unwrap_or(21) as u16;
        let user = b
            .creds
            .username
            .clone()
            .or_else(|| b.config.opt("username").map(|s| s.to_string()))
            .unwrap_or_else(|| "anonymous".into());
        let pass = b
            .creds
            .password
            .clone()
            .or_else(|| b.config.opt("password").map(|s| s.to_string()))
            .unwrap_or_default();
        Ok(Arc::new(Ftp {
            id: b.config.id.clone(),
            host,
            port,
            user,
            pass,
            root: b.config.or("root", "/"),
            read_only: b.config.read_only,
        }))
    }
}

/// One parsed FTP listing line.
#[derive(Debug, Clone, PartialEq)]
pub struct FtpEntry {
    pub name: String,
    pub size: u64,
    pub is_dir: bool,
    pub modified: u64,
}

/// Parse a UNIX `ls -l` style listing line:
/// `-rw-r--r--   1 owner group      1024 Jan 02 03:04 file name.txt`
pub fn parse_unix_listing(line: &str, now: u64) -> Option<FtpEntry> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.len() < 10 {
        return None;
    }
    let mut chars = line.chars();
    let kind = chars.next()?;
    if !matches!(kind, '-' | 'd' | 'l') {
        return None;
    }
    let mut parts = line.split_whitespace();
    let perms = parts.next()?;
    if perms.len() < 10 {
        return None;
    }
    let _links = parts.next()?;
    let _owner = parts.next()?;
    let _group = parts.next()?;
    let size_field = parts.next()?;
    let size: u64 = size_field.parse().ok()?;

    // `Mon DD HH:MM` (current year) or `Mon DD YYYY` (older).
    let m1 = parts.next()?;
    let d1 = parts.next()?;
    let t1 = parts.next()?;
    let month = month_number(m1)?;
    let day: i64 = d1.parse().ok()?;

    let modified = if let Ok(hms) = parse_hms_field(t1) {
        // No year given: assume the current one, which is what ls means.
        let (y, _, _) = omni_core::hash::civil_from_days((now / 86_400) as i64);
        (omni_core::hash::days_from_civil(y, month, day) * 86_400 + hms as i64) as u64
    } else {
        let y: i64 = t1.parse().ok()?;
        (omni_core::hash::days_from_civil(y, month, day) * 86_400) as u64
    };

    // The name is everything after the date fields; it may contain spaces.
    let idx = line
        .match_indices(t1)
        .next()
        .map(|(i, _)| i + t1.len())?;
    let name = line[idx..].trim_start().to_string();
    if name.is_empty() {
        return None;
    }
    Some(FtpEntry {
        name,
        size: if kind == 'd' { 0 } else { size },
        is_dir: kind == 'd',
        modified,
    })
}

/// Parse an MLSD line: `type=file;size=1024;modify=20240102030405; name.txt`
pub fn parse_mlsd(line: &str) -> Option<FtpEntry> {
    let line = line.trim_end_matches(['\r', '\n']);
    let (facts, name) = line.split_once(' ')?;
    let name = name.trim_start();
    if name.is_empty() || name == "." || name == ".." {
        return None;
    }
    let mut is_dir = false;
    let mut size = 0u64;
    let mut modified = 0u64;
    for fact in facts.split(';') {
        let Some((k, v)) = fact.split_once('=') else {
            continue;
        };
        match k.to_ascii_lowercase().as_str() {
            "type" => {
                is_dir = v.eq_ignore_ascii_case("dir") || v.eq_ignore_ascii_case("cdir");
                if v.eq_ignore_ascii_case("cdir") || v.eq_ignore_ascii_case("pdir") {
                    return None;
                }
            }
            "size" => size = v.parse().unwrap_or(0),
            "modify" => modified = parse_mlsd_time(v).unwrap_or(0),
            _ => {}
        }
    }
    Some(FtpEntry {
        name: name.to_string(),
        size: if is_dir { 0 } else { size },
        is_dir,
        modified,
    })
}

fn parse_mlsd_time(v: &str) -> Option<u64> {
    // YYYYMMDDHHMMSS[.sss]
    let digits: String = v.chars().take_while(|c| c.is_ascii_digit()).collect();
    if digits.len() < 14 {
        return None;
    }
    let y: i64 = digits[0..4].parse().ok()?;
    let mo: i64 = digits[4..6].parse().ok()?;
    let d: i64 = digits[6..8].parse().ok()?;
    let h: u64 = digits[8..10].parse().ok()?;
    let mi: u64 = digits[10..12].parse().ok()?;
    let s: u64 = digits[12..14].parse().ok()?;
    Some((omni_core::hash::days_from_civil(y, mo, d) as u64) * 86_400 + h * 3600 + mi * 60 + s)
}

fn month_number(m: &str) -> Option<i64> {
    const M: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let lower = m.to_ascii_lowercase();
    M.iter()
        .position(|x| lower.starts_with(x))
        .map(|i| i as i64 + 1)
}

fn parse_hms_field(t: &str) -> Result<u64> {
    let mut p = t.split(':');
    let h: u64 = p
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| Error::Invalid("no hour".into()))?;
    let m: u64 = p
        .next()
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| Error::Invalid("no minute".into()))?;
    let s = p.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    Ok(h * 3600 + m * 60 + s)
}

/// Parse a whole listing, choosing the format by sniffing the first line.
pub fn parse_listing(text: &str, now: u64) -> Vec<FtpEntry> {
    let mut out = Vec::new();
    for line in text.lines() {
        if line.trim().is_empty() {
            continue;
        }
        let e = if line.contains("type=") && line.contains(';') {
            parse_mlsd(line)
        } else {
            parse_unix_listing(line, now)
        };
        if let Some(e) = e {
            out.push(e);
        }
    }
    out
}

/// A single FTP command/response exchange.
#[derive(Debug)]
pub struct Reply {
    pub code: u16,
    pub text: String,
}

impl Reply {
    pub fn is_positive(&self) -> bool {
        (200..300).contains(&self.code)
    }
    pub fn is_preliminary(&self) -> bool {
        (100..200).contains(&self.code)
    }
    pub fn is_need_password(&self) -> bool {
        self.code == 331 || self.code == 332
    }
}

/// Parse one (possibly multi-line) FTP reply from the first line, reading more
/// lines while the server says "more coming" (`250-...`).
pub fn read_reply<R: BufRead>(r: &mut R) -> Result<Reply> {
    let mut line = String::new();
    if r.read_line(&mut line)? == 0 {
        return Err(Error::Network("FTP server closed the connection".into()));
    }
    let code: u16 = line
        .get(0..3)
        .and_then(|s| s.parse().ok())
        .ok_or_else(|| Error::Corrupt(format!("bad FTP reply: {line:?}")))?;
    let mut text = line.get(4..).unwrap_or("").trim_end().to_string();
    // Multi-line: "250-..." continues until "250 ...".
    if line.as_bytes().get(3) == Some(&b'-') {
        loop {
            let mut more = String::new();
            if r.read_line(&mut more)? == 0 {
                break;
            }
            let done = more.starts_with(&format!("{code} "));
            text.push('\n');
            text.push_str(more.get(4..).unwrap_or("").trim_end());
            if done {
                break;
            }
        }
    }
    Ok(Reply { code, text })
}

/// Parse the host and port out of a `227 Entering Passive Mode (h1,h2,h3,h4,p1,p2)`.
pub fn parse_pasv(text: &str) -> Option<(String, u16)> {
    let open = text.find('(')?;
    let close = text[open..].find(')')? + open;
    let nums: Vec<u16> = text[open + 1..close]
        .split(',')
        .filter_map(|s| s.trim().parse().ok())
        .collect();
    if nums.len() != 6 {
        return None;
    }
    let host = format!("{}.{}.{}.{}", nums[0], nums[1], nums[2], nums[3]);
    let port = nums[4] * 256 + nums[5];
    Some((host, port))
}

/// Parse `229 Entering Extended Passive Mode (|||6446|)`.
pub fn parse_epsv(text: &str) -> Option<u16> {
    let open = text.find('(')?;
    let close = text[open..].find(')')? + open;
    let inner = &text[open + 1..close];
    inner
        .trim_matches('|')
        .rsplit('|')
        .find_map(|s| s.parse().ok())
        .or_else(|| inner.trim_matches('|').parse().ok())
}

/// A live control connection.
struct Conn {
    ctrl: BufReader<TcpStream>,
}

impl Conn {
    fn cmd(&mut self, c: &str) -> Result<Reply> {
        self.ctrl.get_mut().write_all(format!("{c}\r\n").as_bytes())?;
        self.ctrl.get_mut().flush()?;
        read_reply(&mut self.ctrl)
    }

    fn cmd_ok(&mut self, c: &str) -> Result<Reply> {
        let r = self.cmd(c)?;
        if r.is_positive() || r.is_preliminary() {
            Ok(r)
        } else {
            Err(Error::Other(format!("{c} -> {} {}", r.code, r.text)))
        }
    }
}

pub struct Ftp {
    id: String,
    host: String,
    port: u16,
    user: String,
    pass: String,
    root: String,
    read_only: bool,
}

impl std::fmt::Debug for Ftp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Ftp")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("user", &self.user)
            .finish()
    }
}

impl Ftp {
    fn connect(&self) -> Result<Conn> {
        let s = std::net::TcpStream::connect((self.host.as_str(), self.port))
            .map_err(|e| Error::Network(format!("{}:{} — {e}", self.host, self.port)))?;
        s.set_read_timeout(Some(std::time::Duration::from_secs(60)))?;
        let mut c = Conn {
            ctrl: BufReader::new(s),
        };
        let greeting = read_reply(&mut c.ctrl)?;
        if greeting.code != 220 {
            return Err(Error::Other(format!(
                "FTP greeting {}: {}",
                greeting.code, greeting.text
            )));
        }
        let r = c.cmd(&format!("USER {}", self.user))?;
        if r.is_need_password() {
            let r = c.cmd(&format!("PASS {}", self.pass))?;
            if !r.is_positive() {
                return Err(Error::Auth(format!("login failed: {} {}", r.code, r.text)));
            }
        } else if !r.is_positive() {
            return Err(Error::Auth(format!("USER rejected: {}", r.text)));
        }
        // Binary mode, and no weirdness with the data channel.
        let _ = c.cmd("TYPE I");
        Ok(c)
    }

    fn full(&self, path: &str) -> String {
        let rel = omni_core::hash::normalize_path(path).unwrap_or_default();
        let root = self.root.trim_end_matches('/');
        if rel.is_empty() {
            if root.is_empty() {
                "/".to_string()
            } else {
                root.to_string()
            }
        } else {
            format!("{root}/{rel}")
        }
    }

    /// Open a passive data connection.
    fn passive(&self, c: &mut Conn) -> Result<TcpStream> {
        let r = c.cmd("EPSV")?;
        let addr = if r.is_positive() {
            match parse_epsv(&r.text) {
                Some(p) => (self.host.clone(), p),
                None => return Err(Error::Other("bad EPSV reply".into())),
            }
        } else {
            let r = c.cmd("PASV")?;
            parse_pasv(&r.text).ok_or_else(|| Error::Other("bad PASV reply".into()))?
        };
        TcpStream::connect(addr).map_err(|e| Error::Network(format!("data connection: {e}")))
    }

    fn guard_write(&self) -> Result<()> {
        if self.read_only {
            return Err(Error::Auth(format!("backend '{}' is read-only", self.id)));
        }
        Ok(())
    }
}

impl Vfs for Ftp {
    fn id(&self) -> &str {
        &self.id
    }
    fn kind(&self) -> BackendKind {
        BackendKind::Ftp
    }
    fn caps(&self) -> Caps {
        Caps {
            server_side_copy: false,
            ranged_read: true,
            resumable_upload: true,
            empty_dirs: true,
            native_hash: false,
            cheap_rename: true,
            atomic_move: false,
            case_sensitive: true,
            reports_quota: false,
            rate_limited: false,
        }
    }

    fn list(&self, path: &str) -> Result<Vec<Entry>> {
        let mut c = self.connect()?;
        let full = self.full(path);
        // MLSD is machine readable; fall back to LIST on servers without it.
        let modern = {
            let r = c.cmd(&format!("CWD {full}"))?;
            if !r.is_positive() {
                return Err(Error::NotFound(path.to_string()));
            }
            c.cmd("MLSD")
        };
        let now = omni_core::paths::now_unix();
        let text = match modern {
            Ok(r) if r.is_preliminary() || r.code == 150 => {
                let mut data = self.passive(&mut c)?;
                let mut s = String::new();
                let _ = data.read_to_string(&mut s);
                let r = read_reply(&mut c.ctrl)?;
                if !r.is_positive() {
                    return Err(Error::Other(format!("MLSD failed: {}", r.text)));
                }
                s
            }
            _ => {
                // Reconnect: the control channel is mid-conversation.
                let mut c = self.connect()?;
                c.cmd_ok(&format!("CWD {full}"))?;
                let r = c.cmd("LIST")?;
                if !(r.is_preliminary() || r.is_positive()) {
                    return Err(Error::Other(format!("LIST failed: {}", r.text)));
                }
                let mut data = self.passive(&mut c)?;
                let mut s = String::new();
                let _ = data.read_to_string(&mut s);
                let _ = read_reply(&mut c.ctrl);
                s
            }
        };

        let entries = parse_listing(&text, now);
        Ok(entries
            .into_iter()
            .filter(|e| e.name != "." && e.name != "..")
            .map(|e| Entry {
                path: if path.is_empty() {
                    e.name.clone()
                } else {
                    format!("{path}/{}", e.name)
                },
                name: e.name,
                is_dir: e.is_dir,
                size: e.size,
                modified: e.modified,
                id: None,
                hash: None,
                mime: None,
            })
            .collect())
    }

    fn stat(&self, path: &str) -> Result<Entry> {
        let full = self.full(path);
        let mut c = self.connect()?;
        // SIZE then MDTM is two cheap commands and works on every server.
        let size = c.cmd(&format!("SIZE {full}"))?;
        let mdtm = c.cmd(&format!("MDTM {full}"))?;
        if !size.is_positive() && !mdtm.is_positive() {
            // Probably a directory: confirm by CWD.
            let r = c.cmd(&format!("CWD {full}"))?;
            if r.is_positive() {
                return Ok(Entry::dir(path));
            }
            return Err(Error::NotFound(path.to_string()));
        }
        let modified = mdtm
            .text
            .trim()
            .parse_mlsd_time_shim();
        Ok(Entry {
            path: path.to_string(),
            name: omni_vfs::leaf(path).to_string(),
            is_dir: false,
            size: size.text.trim().parse().unwrap_or(0),
            modified,
            id: None,
            hash: None,
            mime: None,
        })
    }

    fn create_dir(&self, path: &str) -> Result<()> {
        self.guard_write()?;
        let mut c = self.connect()?;
        c.cmd_ok(&format!("MKD {}", self.full(path)))?;
        Ok(())
    }

    fn read(&self, path: &str, offset: u64, len: Option<u64>) -> Result<Box<dyn Read + Send + '_>> {
        let mut c = self.connect()?;
        let full = self.full(path);
        if offset > 0 {
            c.cmd_ok(&format!("REST {offset}"))?;
        }
        let r = c.cmd(&format!("RETR {full}"))?;
        if !(r.is_preliminary() || r.is_positive()) {
            return Err(if r.code == 550 {
                Error::NotFound(path.to_string())
            } else {
                Error::Other(r.text)
            });
        }
        let mut data = self.passive(&mut c)?;
        let mut buf = Vec::new();
        match len {
            Some(n) => {
                let mut taken = Read::by_ref(&mut data).take(n);
                taken.read_to_end(&mut buf)?;
            }
            None => {
                data.read_to_end(&mut buf)?;
            }
        }
        Ok(Box::new(std::io::Cursor::new(buf)))
    }

    fn write(
        &self,
        path: &str,
        src: &mut dyn Read,
        size_hint: u64,
        cancel: &Cancel,
    ) -> Result<Entry> {
        self.guard_write()?;
        let mut body = Vec::with_capacity(size_hint as usize);
        let mut buf = vec![0u8; 1 << 20];
        loop {
            cancel.check()?;
            let n = src.read(&mut buf)?;
            if n == 0 {
                break;
            }
            body.extend_from_slice(&buf[..n]);
        }
        let mut c = self.connect()?;
        let r = c.cmd(&format!("STOR {}", self.full(path)))?;
        if !(r.is_preliminary() || r.is_positive()) {
            return Err(Error::Other(r.text));
        }
        let mut data = self.passive(&mut c)?;
        data.write_all(&body)?;
        drop(data);
        let r = read_reply(&mut c.ctrl)?;
        if !r.is_positive() {
            return Err(Error::Other(format!("upload failed: {}", r.text)));
        }
        self.stat(path)
    }

    fn delete(&self, path: &str) -> Result<()> {
        self.guard_write()?;
        let mut c = self.connect()?;
        let full = self.full(path);
        let r = c.cmd(&format!("DELE {full}"))?;
        if r.is_positive() {
            return Ok(());
        }
        c.cmd_ok(&format!("RMD {full}"))?;
        Ok(())
    }

    fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.guard_write()?;
        let mut c = self.connect()?;
        c.cmd_ok(&format!("RNFR {}", self.full(from)))?;
        c.cmd_ok(&format!("RNTO {}", self.full(to)))?;
        Ok(())
    }
}

/// `YYYYMMDDHHMMSS` from MDTM.
trait MdtmShim {
    fn parse_mlsd_time_shim(&self) -> u64;
}

impl MdtmShim for &str {
    fn parse_mlsd_time_shim(&self) -> u64 {
        parse_mlsd_time(self).unwrap_or(0)
    }
}

/// Exposed so the mount layer can reuse the client type.
pub type _ClientAlias = Client;

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_700_000_000; // 2023-11-14

    #[test]
    fn unix_listing_with_time() {
        let e = parse_unix_listing(
            "-rw-r--r--   1 owner group      1024 Nov 14 09:15 report final.pdf",
            NOW,
        )
        .unwrap();
        assert_eq!(e.name, "report final.pdf");
        assert_eq!(e.size, 1024);
        assert!(!e.is_dir);
        let (_, _, _) = omni_core::hash::civil_from_days((e.modified / 86_400) as i64);
        assert_eq!(e.modified % 86_400, 9 * 3600 + 15 * 60);
    }

    #[test]
    fn unix_listing_with_year() {
        let e = parse_unix_listing("drwxr-xr-x 2 o g 4096 Jan 02 2021 archive", NOW).unwrap();
        assert!(e.is_dir);
        assert_eq!(e.size, 0);
        assert_eq!(e.name, "archive");
        let (y, _, _) = omni_core::hash::civil_from_days((e.modified / 86_400) as i64);
        assert_eq!(y, 2021);
    }

    #[test]
    fn mlsd_lines() {
        let e = parse_mlsd("type=file;size=2048;modify=20240102030405; movie.mkv").unwrap();
        assert_eq!(e.name, "movie.mkv");
        assert_eq!(e.size, 2048);
        assert!(!e.is_dir);
        let d = parse_mlsd("type=dir;modify=20240102030405; Photos").unwrap();
        assert!(d.is_dir);
        // cdir/pdir are skipped
        assert!(parse_mlsd("type=cdir; .").is_none());
        assert!(parse_mlsd("type=pdir; ..").is_none());
    }

    #[test]
    fn listing_sniffs_the_format() {
        let text = "type=file;size=10; a.txt\n-rw-r--r-- 1 o g 20 Nov 14 09:15 b.txt\n";
        let v = parse_listing(text, NOW);
        assert_eq!(v.len(), 2);
        assert_eq!(v[0].name, "a.txt");
        assert_eq!(v[1].size, 20);
    }

    #[test]
    fn pasv_and_epsv_parsing() {
        assert_eq!(
            parse_pasv("227 Entering Passive Mode (192,168,1,5,200,45)."),
            Some(("192.168.1.5".to_string(), 200 * 256 + 45))
        );
        assert_eq!(parse_epsv("229 Entering Extended Passive Mode (|||6446|)"), Some(6446));
        assert_eq!(parse_pasv("garbage"), None);
    }

    #[test]
    fn multiline_reply_is_assembled() {
        let raw = b"220-First line\r\n220-Second\r\n220 Done\r\n";
        let mut r = std::io::BufReader::new(&raw[..]);
        let reply = read_reply(&mut r).unwrap();
        assert_eq!(reply.code, 220);
        assert!(reply.text.contains("Second"));
        assert!(reply.text.contains("Done"));
    }

    #[test]
    fn single_line_reply() {
        let raw = b"331 Please specify the password.\r\n";
        let mut r = std::io::BufReader::new(&raw[..]);
        let reply = read_reply(&mut r).unwrap();
        assert_eq!(reply.code, 331);
        assert!(reply.is_need_password());
    }

    #[test]
    fn mdtm_time_parsing() {
        assert!(parse_mlsd_time("20240102030405").is_some());
        assert_eq!(
            parse_mlsd_time("20240102030405"),
            Some(omni_core::hash::days_from_civil(2024, 1, 2) as u64 * 86400 + 3 * 3600 + 4 * 60 + 5)
        );
        assert!(parse_mlsd_time("nope").is_none());
    }
}

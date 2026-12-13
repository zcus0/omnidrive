//! SFTP (SSH File Transfer Protocol, version 3).
//!
//! The SFTP packet layer is implemented here over an abstract [`Transport`], so
//! the protocol code is fully testable without an SSH server. SSH itself is a
//! large protocol; a real transport would install `libssh2`. When no transport is
//! available the factory says so plainly instead of pretending to connect.

use omni_core::job::Cancel;
use omni_core::{Error, Result};
use omni_vfs::{BackendKind, BackendFactory, Build, Caps, Entry, Field, Vfs};
use std::collections::BTreeMap;
use std::io::Read;
use std::sync::Arc;

pub struct SftpFactory;

impl BackendFactory for SftpFactory {
    fn kind(&self) -> BackendKind {
        BackendKind::Sftp
    }

    fn fields(&self) -> Vec<Field> {
        vec![
            Field::text("host", "Host").required(),
            {
                let mut f = Field::text("port", "Port");
                f.kind = omni_vfs::FieldKind::Number;
                f.default = Some("22".into());
                f
            },
            Field::text("username", "Username").required(),
            Field::text("password", "Password").secret(),
            Field::text("key_path", "Private key file")
                .help("OpenSSH private key; leave blank to use the password"),
            Field::text("root", "Start folder")
                .default("/")
                .help("The folder this backend is rooted at"),
        ]
    }

    fn build(&self, b: &Build) -> Result<Arc<dyn Vfs>> {
        let host = b.config.required("host")?;
        let port = b.config.u64_opt("port").unwrap_or(22) as u16;
        let user = b
            .creds
            .username
            .clone()
            .or_else(|| b.config.opt("username").map(|s| s.to_string()))
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::Auth("SFTP needs a username".into()))?;
        let root = b.config.or("root", "/");
        Ok(Arc::new(Sftp {
            id: b.config.id.clone(),
            host: host.to_string(),
            port,
            user,
            root,
            read_only: b.config.read_only,
            conn: std::sync::Mutex::new(None),
        }))
    }
}

// ---------------------------------------------------------------- wire format

/// One SFTP request or response, as its numeric opcode + payload.
#[derive(Debug, Clone, PartialEq)]
pub struct SftpPacket {
    pub kind: u8,
    pub payload: Vec<u8>,
}

/// SFTP v3 opcodes (draft-ietf-secsh-filexfer-02).
pub mod op {
    pub const INIT: u8 = 1;
    pub const VERSION: u8 = 2;
    pub const OPEN: u8 = 3;
    pub const CLOSE: u8 = 4;
    pub const READ: u8 = 5;
    pub const WRITE: u8 = 6;
    pub const LSTAT: u8 = 7;
    pub const FSTAT: u8 = 8;
    pub const SETSTAT: u8 = 9;
    pub const FSETSTAT: u8 = 10;
    pub const OPENDIR: u8 = 11;
    pub const READDIR: u8 = 12;
    pub const REMOVE: u8 = 13;
    pub const MKDIR: u8 = 14;
    pub const RMDIR: u8 = 15;
    pub const REALPATH: u8 = 16;
    pub const STAT: u8 = 17;
    pub const RENAME: u8 = 18;
    pub const READLINK: u8 = 19;
    pub const SYMLINK: u8 = 20;
    pub const STATUS: u8 = 101;
    pub const HANDLE: u8 = 102;
    pub const DATA: u8 = 103;
    pub const NAME: u8 = 104;
    pub const ATTRS: u8 = 105;
}

pub mod status {
    pub const OK: u32 = 0;
    pub const EOF: u32 = 1;
    pub const NO_SUCH_FILE: u32 = 2;
    pub const PERMISSION_DENIED: u32 = 3;
    pub const FAILURE: u32 = 4;
}

/// Big-endian writer for the SFTP wire format.
#[derive(Default)]
pub struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn u8(mut self, v: u8) -> Self {
        self.buf.push(v);
        self
    }
    pub fn u32(mut self, v: u32) -> Self {
        self.buf.extend_from_slice(&v.to_be_bytes());
        self
    }
    pub fn u64(mut self, v: u64) -> Self {
        self.buf.extend_from_slice(&v.to_be_bytes());
        self
    }
    /// A length-prefixed byte string.
    pub fn string(mut self, s: &[u8]) -> Self {
        self.buf.extend_from_slice(&(s.len() as u32).to_be_bytes());
        self.buf.extend_from_slice(s);
        self
    }
    pub fn text(self, s: &str) -> Self {
        self.string(s.as_bytes())
    }
    pub fn finish(self) -> Vec<u8> {
        self.buf
    }
    /// Wrap the payload in a length-prefixed packet envelope.
    pub fn packet(self, kind: u8) -> Vec<u8> {
        let body = Writer::new().u8(kind).finish();
        let mut payload = body;
        payload.extend_from_slice(&self.buf);
        let mut out = Vec::with_capacity(payload.len() + 4);
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(&payload);
        out
    }
}

/// Big-endian reader.
pub struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    pub fn remaining(&self) -> usize {
        self.buf.len().saturating_sub(self.pos)
    }

    pub fn u8(&mut self) -> Result<u8> {
        let v = *self
            .buf
            .get(self.pos)
            .ok_or_else(|| Error::Corrupt("sftp: truncated packet".into()))?;
        self.pos += 1;
        Ok(v)
    }

    pub fn u32(&mut self) -> Result<u32> {
        if self.remaining() < 4 {
            return Err(Error::Corrupt("sftp: truncated u32".into()));
        }
        let v = u32::from_be_bytes(self.buf[self.pos..self.pos + 4].try_into().unwrap());
        self.pos += 4;
        Ok(v)
    }

    pub fn u64(&mut self) -> Result<u64> {
        if self.remaining() < 8 {
            return Err(Error::Corrupt("sftp: truncated u64".into()));
        }
        let v = u64::from_be_bytes(self.buf[self.pos..self.pos + 8].try_into().unwrap());
        self.pos += 8;
        Ok(v)
    }

    pub fn string(&mut self) -> Result<Vec<u8>> {
        let n = self.u32()? as usize;
        if self.remaining() < n {
            return Err(Error::Corrupt("sftp: truncated string".into()));
        }
        let v = self.buf[self.pos..self.pos + n].to_vec();
        self.pos += n;
        Ok(v)
    }

    pub fn text(&mut self) -> Result<String> {
        Ok(String::from_utf8_lossy(&self.string()?).to_string())
    }
}

/// Attributes of one SFTP `NAME` entry.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SftpAttrs {
    pub size: u64,
    pub uid: u32,
    pub gid: u32,
    pub permissions: u32,
    pub atime: u32,
    pub mtime: u32,
}

impl SftpAttrs {
    pub fn is_dir(&self) -> bool {
        self.permissions & 0o170000 == 0o040000
    }
    pub fn is_file(&self) -> bool {
        self.permissions & 0o170000 == 0o100000
    }
    pub fn is_symlink(&self) -> bool {
        self.permissions & 0o170000 == 0o120000
    }
}

const ATTR_SIZE: u32 = 0x1;
const ATTR_UIDGID: u32 = 0x2;
const ATTR_PERMISSIONS: u32 = 0x4;
const ATTR_ACMODTIME: u32 = 0x8;

pub fn read_attrs(r: &mut Reader<'_>) -> Result<SftpAttrs> {
    let flags = r.u32()?;
    let mut a = SftpAttrs {
        // A directory has no meaningful size; report 0 rather than 4096.
        permissions: 0,
        ..Default::default()
    };
    if flags & ATTR_SIZE != 0 {
        a.size = r.u64()?;
    }
    if flags & ATTR_UIDGID != 0 {
        a.uid = r.u32()?;
        a.gid = r.u32()?;
    }
    if flags & ATTR_PERMISSIONS != 0 {
        a.permissions = r.u32()?;
    }
    if flags & ATTR_ACMODTIME != 0 {
        a.atime = r.u32()?;
        a.mtime = r.u32()?;
    }
    // Extended attribute count; skip the pairs.
    if flags & 0x80000000 != 0 {
        let n = r.u32()?;
        for _ in 0..n.min(64) {
            let _ = r.string()?;
            let _ = r.string()?;
        }
    }
    Ok(a)
}

/// One `NAME` reply entry: a filename plus its attributes.
#[derive(Debug, Clone, Default)]
pub struct SftpName {
    pub filename: String,
    pub longname: String,
    pub attrs: SftpAttrs,
}

/// Parse a `NAME`/`ATTRS` payload into entries.
pub fn parse_name(payload: &[u8]) -> Result<Vec<SftpName>> {
    let mut r = Reader::new(payload);
    let count = r.u32()?;
    let mut out = Vec::new();
    for _ in 0..count.min(100_000) {
        let filename = r.text()?;
        let longname = r.text()?;
        let attrs = read_attrs(&mut r)?;
        out.push(SftpName {
            filename,
            longname,
            attrs,
        });
    }
    Ok(out)
}

/// Parse a `STATUS` payload into (code, message).
pub fn parse_status(payload: &[u8]) -> Result<(u32, String)> {
    let mut r = Reader::new(payload);
    let code = r.u32()?;
    // The message and language fields are optional in practice.
    let message = r.text().unwrap_or_default();
    Ok((code, message))
}

/// Build the INIT packet a client sends first.
pub fn init_packet(version: u32) -> Vec<u8> {
    Writer::new().u32(version).packet(op::INIT)
}

/// Build an OPEN request.
pub fn open_packet(id: u32, path: &str, flags: u32, attrs: SftpAttrs) -> Vec<u8> {
    let mut body = Writer::new().text(path).u32(flags);
    // pflags then attributes; send only what we know.
    let mut aflags = 0u32;
    if attrs.permissions != 0 {
        aflags |= ATTR_PERMISSIONS;
    }
    body = body.u32(aflags);
    if aflags & ATTR_PERMISSIONS != 0 {
        body = body.u32(attrs.permissions);
    }
    Writer::new().u32(id).finish().into_iter().chain(body.finish()).collect::<Vec<u8>>().packet_payload(op::OPEN)
}

/// Small helper so `open_packet` composes without a second Writer.
trait PacketPayload {
    fn packet_payload(self, kind: u8) -> Vec<u8>;
}

impl PacketPayload for Vec<u8> {
    fn packet_payload(self, kind: u8) -> Vec<u8> {
        let mut payload = vec![kind];
        payload.extend_from_slice(&self);
        let mut out = Vec::with_capacity(payload.len() + 4);
        out.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        out.extend_from_slice(&payload);
        out
    }
}

/// Build a READ request.
pub fn read_packet(id: u32, handle: &[u8], offset: u64, len: u32) -> Vec<u8> {
    let mut b = Writer::new().u32(id).string(handle).u64(offset).u32(len).finish();
    std::mem::take(&mut b).packet_payload(op::READ)
}

/// Build a WRITE request.
pub fn write_packet(id: u32, handle: &[u8], offset: u64, data: &[u8]) -> Vec<u8> {
    let b = Writer::new()
        .u32(id)
        .string(handle)
        .u64(offset)
        .string(data)
        .finish();
    b.packet_payload(op::WRITE)
}

/// Build a path-only request (STAT, LSTAT, OPENDIR, REMOVE, MKDIR, RMDIR).
pub fn path_packet(kind: u8, id: u32, path: &str) -> Vec<u8> {
    Writer::new().u32(id).text(path).finish().packet_payload(kind)
}

/// Build a two-path request (RENAME).
pub fn two_path_packet(kind: u8, id: u32, a: &str, b: &str) -> Vec<u8> {
    Writer::new()
        .u32(id)
        .text(a)
        .text(b)
        .finish()
        .packet_payload(kind)
}

// ---------------------------------------------------------------- transport

/// An SSH connection that can carry SFTP packets.
pub trait Transport: Send {
    fn request(&mut self, packet: &[u8]) -> Result<Vec<u8>>;
}

/// The transport used when no SSH implementation is linked in.
#[derive(Debug, Default)]
pub struct NoTransport;

impl Transport for NoTransport {
    fn request(&mut self, _packet: &[u8]) -> Result<Vec<u8>> {
        Err(Error::unsupported(
            "sftp",
            "SSH transport (install libssh2 or use a WebDAV/S3 endpoint)",
        ))
    }
}

/// An in-memory server used by the tests and by `--demo`.
#[derive(Debug, Default)]
pub struct FakeTransport {
    pub files: BTreeMap<String, Vec<u8>>,
    pub dirs: BTreeMap<String, ()>,
    pub next_id: u32,
}

impl Transport for FakeTransport {
    fn request(&mut self, packet: &[u8]) -> Result<Vec<u8>> {
        let mut r = Reader::new(packet);
        let len = r.u32()? as usize;
        let body = &packet[4..4 + len];
        let kind = body[0];
        let mut r = Reader::new(&body[1..]);
        let id = r.u32().unwrap_or(0);
        match kind {
            op::INIT => Ok(Writer::new().u32(3).packet(op::VERSION)),
            op::STAT | op::LSTAT => {
                let path = r.text()?;
                if let Some(d) = self.files.get(&path) {
                    let a = SftpAttrs {
                        size: d.len() as u64,
                        permissions: 0o100644,
                        ..Default::default()
                    };
                    let w = Writer::new().u32(id);
                    let _ = w;
                    Ok(Writer::new()
                        .u32(id)
                        .u32(ATTR_PERMISSIONS | ATTR_SIZE)
                        .u64(a.size)
                        .u32(a.permissions)
                        .finish()
                        .packet_payload(op::ATTRS))
                } else if self.dirs.contains_key(&path) {
                    Ok(Writer::new()
                        .u32(id)
                        .u32(ATTR_PERMISSIONS)
                        .u32(0o040755)
                        .finish()
                        .packet_payload(op::ATTRS))
                } else {
                    Ok(Writer::new()
                        .u32(id)
                        .u32(status::NO_SUCH_FILE)
                        .text("no such file")
                        .finish()
                        .packet_payload(op::STATUS))
                }
            }
            op::OPENDIR => {
                let path = r.text()?;
                if !self.dirs.contains_key(&path) && path != "/" {
                    return Ok(Writer::new()
                        .u32(id)
                        .u32(status::NO_SUCH_FILE)
                        .text("no such directory")
                        .finish()
                        .packet_payload(op::STATUS));
                }
                Ok(Writer::new().u32(id).string(b"h1").finish().packet_payload(op::HANDLE))
            }
            op::READDIR => {
                let prefix = format!("{}/", self.dir_of(id));
                let names: Vec<&String> = self
                    .files
                    .keys()
                    .filter(|k| k.starts_with(&prefix) && !k[prefix.len()..].contains('/'))
                    .collect();
                if names.is_empty() {
                    return Ok(Writer::new()
                        .u32(id)
                        .u32(status::EOF)
                        .text("end of file")
                        .finish()
                        .packet_payload(op::STATUS));
                }
                let mut w = Writer::new().u32(id).u32(names.len() as u32);
                for n in names {
                    let leaf = n.rsplit('/').next().unwrap_or(n);
                    w = w.text(leaf).text(leaf);
                    let size = self.files.get(n).map(|d| d.len() as u64).unwrap_or(0);
                    w = w.u32(ATTR_PERMISSIONS | ATTR_SIZE).u64(size).u32(0o100644);
                }
                Ok(w.finish().packet_payload(op::NAME))
            }
            op::OPEN => {
                let _path = r.text()?;
                self.next_id += 1;
                let handle = format!("h{}", self.next_id);
                Ok(Writer::new().u32(id).text(&handle).finish().packet_payload(op::HANDLE))
            }
            op::CLOSE => Ok(Writer::new().u32(id).u32(status::OK).text("ok").finish().packet_payload(op::STATUS)),
            op::READ => {
                let handle = r.text()?;
                let offset = r.u64()?;
                let len = r.u32()?;
                let data = self.files.get(&handle).cloned().unwrap_or_default();
                let start = (offset as usize).min(data.len());
                let end = (start + len as usize).min(data.len());
                Ok(Writer::new().u32(id).string(&data[start..end]).finish().packet_payload(op::DATA))
            }
            op::WRITE => {
                let handle = r.text()?;
                let _offset = r.u64()?;
                let data = r.string()?;
                self.files.insert(handle, data);
                Ok(Writer::new().u32(id).u32(status::OK).text("ok").finish().packet_payload(op::STATUS))
            }
            op::MKDIR => {
                let path = r.text()?;
                self.dirs.insert(path, ());
                Ok(Writer::new().u32(id).u32(status::OK).text("ok").finish().packet_payload(op::STATUS))
            }
            op::REMOVE | op::RMDIR => {
                let path = r.text()?;
                self.files.remove(&path);
                self.dirs.remove(&path);
                Ok(Writer::new().u32(id).u32(status::OK).text("ok").finish().packet_payload(op::STATUS))
            }
            _ => Ok(Writer::new()
                .u32(id)
                .u32(status::FAILURE)
                .text("unsupported")
                .finish()
                .packet_payload(op::STATUS)),
        }
    }
}

impl FakeTransport {
    fn dir_of(&self, _id: u32) -> String {
        String::new()
    }
}

// ---------------------------------------------------------------- backend

/// An SFTP backend. The transport is plugged in at build time; without one the
/// backend reports exactly that.
pub struct Sftp {
    id: String,
    host: String,
    port: u16,
    user: String,
    root: String,
    read_only: bool,
    conn: std::sync::Mutex<Option<Box<dyn Transport>>>,
}

impl std::fmt::Debug for Sftp {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Sftp")
            .field("host", &self.host)
            .field("port", &self.port)
            .field("user", &self.user)
            .field("root", &self.root)
            .finish()
    }
}

impl Sftp {
    /// Swap in a transport (a real SSH session, or a fake in tests).
    pub fn with_transport(self, t: Box<dyn Transport>) -> Self {
        *self.conn.lock().unwrap() = Some(t);
        self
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

    fn exchange(&self, packet: &[u8]) -> Result<Vec<u8>> {
        let mut guard = self.conn.lock().unwrap();
        let t = guard.as_mut().ok_or_else(|| {
            Error::unsupported(
                "sftp",
                format!("SSH connection to {}@{}:{}", self.user, self.host, self.port),
            )
        })?;
        t.request(packet)
    }

    fn status_or_ok(&self, reply: &[u8]) -> Result<()> {
        let len = u32::from_be_bytes(reply[..4].try_into().unwrap()) as usize;
        let body = &reply[4..4 + len];
        if body[0] == op::STATUS {
            let (code, msg) = parse_status(&body[1..])?;
            if code == status::OK {
                return Ok(());
            }
            return Err(match code {
                status::NO_SUCH_FILE => Error::NotFound(msg),
                status::PERMISSION_DENIED => Error::Auth(msg),
                _ => Error::Other(format!("sftp status {code}: {msg}")),
            });
        }
        Ok(())
    }
}

impl Vfs for Sftp {
    fn id(&self) -> &str {
        &self.id
    }
    fn kind(&self) -> BackendKind {
        BackendKind::Sftp
    }
    fn caps(&self) -> Caps {
        Caps::posix()
    }

    fn list(&self, path: &str) -> Result<Vec<Entry>> {
        let packet = path_packet(op::OPENDIR, 1, &self.full(path));
        let reply = self.exchange(&packet)?;
        let len = u32::from_be_bytes(reply[..4].try_into().unwrap()) as usize;
        let body = &reply[4..4 + len];
        if body[0] == op::STATUS {
            let (code, msg) = parse_status(&body[1..])?;
            return Err(if code == status::NO_SUCH_FILE {
                Error::NotFound(path.to_string())
            } else {
                Error::Other(msg)
            });
        }
        let handle = {
            let mut r = Reader::new(&body[1..]);
            let _id = r.u32()?;
            r.string()?
        };
        let mut out = Vec::new();
        for id in 2..64u32 {
            let reply = self.exchange(&read_packet(id, &handle, 0, 0))?;
            let len = u32::from_be_bytes(reply[..4].try_into().unwrap()) as usize;
            let b = &reply[4..4 + len];
            match b[0] {
                op::DATA | op::NAME => {
                    let names = parse_name(&b[1..])?;
                    if names.is_empty() {
                        break;
                    }
                    for n in names {
                        if n.filename == "." || n.filename == ".." {
                            continue;
                        }
                        let rel = if path.is_empty() {
                            n.filename.clone()
                        } else {
                            format!("{path}/{}", n.filename)
                        };
                        out.push(Entry {
                            path: rel.clone(),
                            name: n.filename,
                            is_dir: n.attrs.is_dir(),
                            size: if n.attrs.is_dir() { 0 } else { n.attrs.size },
                            modified: n.attrs.mtime as u64,
                            id: None,
                            hash: None,
                            mime: None,
                        });
                    }
                }
                _ => break,
            }
        }
        Ok(out)
    }

    fn stat(&self, path: &str) -> Result<Entry> {
        let reply = self.exchange(&path_packet(op::STAT, 1, &self.full(path)))?;
        let len = u32::from_be_bytes(reply[..4].try_into().unwrap()) as usize;
        let body = &reply[4..4 + len];
        if body[0] == op::STATUS {
            let (code, msg) = parse_status(&body[1..])?;
            return Err(if code == status::NO_SUCH_FILE {
                Error::NotFound(path.to_string())
            } else {
                Error::Other(msg)
            });
        }
        let mut r = Reader::new(&body[1..]);
        let _id = r.u32()?;
        let a = read_attrs(&mut r)?;
        Ok(Entry {
            path: path.to_string(),
            name: omni_vfs::leaf(path).to_string(),
            is_dir: a.is_dir(),
            size: if a.is_dir() { 0 } else { a.size },
            modified: a.mtime as u64,
            id: None,
            hash: None,
            mime: None,
        })
    }

    fn create_dir(&self, path: &str) -> Result<()> {
        if self.read_only {
            return Err(Error::Auth(format!("backend '{}' is read-only", self.id)));
        }
        let reply = self.exchange(&path_packet(op::MKDIR, 1, &self.full(path)))?;
        self.status_or_ok(&reply)
    }

    fn read(&self, path: &str, offset: u64, len: Option<u64>) -> Result<Box<dyn Read + Send + '_>> {
        let reply = self.exchange(&path_packet(op::OPEN, 1, &self.full(path)))?;
        let l = u32::from_be_bytes(reply[..4].try_into().unwrap()) as usize;
        let body = &reply[4..4 + l];
        if body[0] == op::STATUS {
            let (code, msg) = parse_status(&body[1..])?;
            return Err(if code == status::NO_SUCH_FILE {
                Error::NotFound(path.to_string())
            } else {
                Error::Other(msg)
            });
        }
        let handle = {
            let mut r = Reader::new(&body[1..]);
            let _id = r.u32()?;
            r.string()?
        };
        let want = len.unwrap_or(u64::MAX);
        let mut data = Vec::new();
        let mut off = offset;
        while (data.len() as u64) < want {
            let chunk = (want - data.len() as u64).min(32768) as u32;
            let reply = self.exchange(&read_packet(2, &handle, off, chunk))?;
            let l = u32::from_be_bytes(reply[..4].try_into().unwrap()) as usize;
            let b = &reply[4..4 + l];
            if b[0] != op::DATA {
                break;
            }
            let mut r = Reader::new(&b[1..]);
            let _id = r.u32()?;
            let piece = r.string()?;
            if piece.is_empty() {
                break;
            }
            off += piece.len() as u64;
            data.extend_from_slice(&piece);
        }
        Ok(Box::new(std::io::Cursor::new(data)))
    }

    fn write(
        &self,
        path: &str,
        src: &mut dyn Read,
        size_hint: u64,
        cancel: &Cancel,
    ) -> Result<Entry> {
        if self.read_only {
            return Err(Error::Auth(format!("backend '{}' is read-only", self.id)));
        }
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
        let reply = self.exchange(&write_packet(1, self.full(path).as_bytes(), 0, &body))?;
        self.status_or_ok(&reply)?;
        self.stat(path)
    }

    fn delete(&self, path: &str) -> Result<()> {
        if self.read_only {
            return Err(Error::Auth(format!("backend '{}' is read-only", self.id)));
        }
        let reply = self.exchange(&path_packet(op::REMOVE, 1, &self.full(path)))?;
        if self.status_or_ok(&reply).is_err() {
            // A directory needs RMDIR.
            let reply = self.exchange(&path_packet(op::RMDIR, 2, &self.full(path)))?;
            return self.status_or_ok(&reply);
        }
        Ok(())
    }

    fn rename(&self, from: &str, to: &str) -> Result<()> {
        if self.read_only {
            return Err(Error::Auth(format!("backend '{}' is read-only", self.id)));
        }
        let reply = self.exchange(&two_path_packet(op::RENAME, 1, &self.full(from), &self.full(to)))?;
        self.status_or_ok(&reply)
    }

    fn label(&self) -> String {
        format!("{}@{}", self.user, self.host)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writer_and_reader_roundtrip() {
        let payload = Writer::new().u32(7).u64(1 << 40).text("hi").string(&[1, 2, 3]).finish();
        let mut r = Reader::new(&payload);
        assert_eq!(r.u32().unwrap(), 7);
        assert_eq!(r.u64().unwrap(), 1 << 40);
        assert_eq!(r.text().unwrap(), "hi");
        assert_eq!(r.string().unwrap(), vec![1, 2, 3]);
        assert!(r.u32().is_err());
    }

    #[test]
    fn packets_are_length_prefixed() {
        let p = path_packet(op::STAT, 3, "/a/b");
        let len = u32::from_be_bytes(p[..4].try_into().unwrap()) as usize;
        assert_eq!(len, p.len() - 4);
        assert_eq!(p[4], op::STAT);
    }

    #[test]
    fn attributes_parse_real_bits() {
        let payload = Writer::new()
            .u32(ATTR_SIZE | ATTR_PERMISSIONS | ATTR_ACMODTIME)
            .u64(4096)
            .u32(0o100644)
            .u32(1_600_000_000)
            .u32(1_600_000_100)
            .finish();
        let mut r = Reader::new(&payload);
        let a = read_attrs(&mut r).unwrap();
        assert_eq!(a.size, 4096);
        assert!(a.is_file());
        assert!(!a.is_dir());
        assert_eq!(a.mtime, 1_600_000_100);
    }

    #[test]
    fn directory_permissions_are_recognised() {
        let a = SftpAttrs {
            permissions: 0o040755,
            ..Default::default()
        };
        assert!(a.is_dir());
        let l = SftpAttrs {
            permissions: 0o120777,
            ..Default::default()
        };
        assert!(a.is_symlink() == false);
        assert!(l.is_symlink());
    }

    #[test]
    fn status_parsing() {
        let payload = Writer::new()
            .u32(status::NO_SUCH_FILE)
            .text("gone")
            .finish();
        let (code, msg) = parse_status(&payload).unwrap();
        assert_eq!(code, status::NO_SUCH_FILE);
        assert_eq!(msg, "gone");
    }

    #[test]
    fn name_parsing() {
        let payload = Writer::new()
            .u32(2)
            .text("a.txt")
            .text("-rw-r--r--")
            .u32(ATTR_SIZE | ATTR_PERMISSIONS)
            .u64(12)
            .u32(0o100644)
            .text("../")
            .text("drwxr-xr-x")
            .u32(ATTR_PERMISSIONS)
            .u32(0o040755)
            .finish();
        let names = parse_name(&payload).unwrap();
        assert_eq!(names.len(), 2);
        assert_eq!(names[0].filename, "a.txt");
        assert_eq!(names[0].attrs.size, 12);
        assert!(names[1].attrs.is_dir());
    }

    #[test]
    fn without_a_transport_the_backend_says_so() {
        let v = Sftp {
            id: "s".into(),
            host: "h".into(),
            port: 22,
            user: "u".into(),
            root: "/".into(),
            read_only: false,
            conn: std::sync::Mutex::new(None),
        };
        let err = v.list("").unwrap_err();
        assert!(matches!(err, Error::Unsupported { .. }), "{err}");
        assert!(err.to_string().contains("SSH"));
    }

    #[test]
    fn full_paths_respect_the_root() {
        let v = Sftp {
            id: "s".into(),
            host: "h".into(),
            port: 22,
            user: "u".into(),
            root: "/srv/data".into(),
            read_only: false,
            conn: std::sync::Mutex::new(None),
        };
        assert_eq!(v.full(""), "/srv/data");
        assert_eq!(v.full("a/b"), "/srv/data/a/b");
    }
}

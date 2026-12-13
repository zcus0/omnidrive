//! Provider configuration, the registry that turns config into a live `Vfs`,
//! and an in-memory backend used by tests across the workspace.

use crate::{BackendKind, Caps, Entry, Space, Vfs};
use omni_core::job::Cancel;
use omni_core::{Error, Result};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io::{Cursor, Read};
use std::path::PathBuf;
use std::sync::Arc;

/// One configured backend, as persisted in `providers.json`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProviderConfig {
    /// Stable id, referenced by pools, clusters, mounts and sync jobs.
    pub id: String,
    /// What the user calls it.
    pub name: String,
    pub kind: BackendKind,
    /// Non-secret settings: host, port, bucket, region, username, base path…
    #[serde(default)]
    pub options: BTreeMap<String, String>,
    /// Key of the credential entry in the OS keyring / encrypted token store.
    /// Never the secret itself.
    #[serde(default)]
    pub credentials_ref: Option<String>,
    /// Reachable without credentials (e.g. anonymous S3 bucket).
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub created_unix: u64,
}

impl ProviderConfig {
    pub fn new(id: impl Into<String>, name: impl Into<String>, kind: BackendKind) -> Self {
        Self {
            id: id.into(),
            name: name.into(),
            kind,
            options: BTreeMap::new(),
            credentials_ref: None,
            read_only: false,
            enabled: true,
            created_unix: omni_core::paths::now_unix(),
        }
    }

    pub fn with(mut self, k: &str, v: impl Into<String>) -> Self {
        self.options.insert(k.to_string(), v.into());
        self
    }

    pub fn opt(&self, k: &str) -> Option<&str> {
        self.options.get(k).map(|s| s.as_str())
    }

    /// Option with a fallback.
    pub fn or(&self, k: &str, default: &str) -> String {
        self.opt(k).unwrap_or(default).to_string()
    }

    pub fn required(&self, k: &str) -> Result<&str> {
        self.opt(k)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| Error::Config(format!("'{}' needs a '{k}' setting", self.name)))
    }

    pub fn u64_opt(&self, k: &str) -> Option<u64> {
        self.opt(k).and_then(|v| v.parse().ok())
    }

    pub fn bool_opt(&self, k: &str) -> bool {
        matches!(
            self.opt(k).map(|v| v.to_ascii_lowercase()),
            Some(v) if v == "true" || v == "1" || v == "yes" || v == "on"
        )
    }
}

/// Credentials for one backend, kept out of `providers.json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Credentials {
    #[serde(default)]
    pub username: Option<String>,
    #[serde(default)]
    pub password: Option<String>,
    #[serde(default)]
    pub access_token: Option<String>,
    #[serde(default)]
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub client_id: Option<String>,
    #[serde(default)]
    pub client_secret: Option<String>,
    /// Unix seconds; 0 means "no expiry".
    #[serde(default)]
    pub expires_at: u64,
    #[serde(default)]
    pub extra: BTreeMap<String, String>,
}

impl Credentials {
    pub fn bare_password(user: impl Into<String>, pass: impl Into<String>) -> Self {
        Self {
            username: Some(user.into()),
            password: Some(pass.into()),
            ..Default::default()
        }
    }

    /// An OAuth token is valid with 60 s of slack for clock drift.
    pub fn token_valid(&self) -> bool {
        self.access_token.is_some()
            && (self.expires_at == 0 || self.expires_at > omni_core::paths::now_unix() + 60)
    }
}

/// Everything a backend needs to come to life.
#[derive(Debug, Clone)]
pub struct Build {
    pub config: ProviderConfig,
    pub creds: Credentials,
    /// Where the backend may cache bodies and metadata.
    pub cache_dir: PathBuf,
}

/// Constructs one backend. Registered once at startup.
pub trait BackendFactory: Send + Sync {
    fn kind(&self) -> BackendKind;
    /// Build a live backend, or explain exactly what is missing.
    fn build(&self, b: &Build) -> Result<Arc<dyn Vfs>>;
    /// Field names the settings form should show.
    fn fields(&self) -> Vec<Field>;
    /// Does this backend need credentials to work?
    fn needs_auth(&self) -> bool {
        true
    }
}

/// One row in the "add a provider" form.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Field {
    pub key: String,
    pub label: String,
    pub kind: FieldKind,
    pub required: bool,
    pub default: Option<String>,
    pub help: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FieldKind {
    Text,
    Password,
    Number,
    Bool,
    Url,
}

impl Field {
    pub fn text(key: &str, label: &str) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            kind: FieldKind::Text,
            required: false,
            default: None,
            help: None,
        }
    }
    pub fn required(mut self) -> Self {
        self.required = true;
        self
    }
    pub fn secret(mut self) -> Self {
        self.kind = FieldKind::Password;
        self
    }
    pub fn default(mut self, v: &str) -> Self {
        self.default = Some(v.into());
        self
    }
    pub fn help(mut self, v: &str) -> Self {
        self.help = Some(v.into());
        self
    }
}

/// All known backend factories, keyed by kind.
#[derive(Default)]
pub struct Registry {
    factories: std::collections::HashMap<BackendKind, Arc<dyn BackendFactory>>,
}

impl Registry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&mut self, f: Arc<dyn BackendFactory>) {
        self.factories.insert(f.kind(), f);
    }

    pub fn kinds(&self) -> Vec<BackendKind> {
        let mut v: Vec<BackendKind> = self.factories.keys().copied().collect();
        v.sort_by_key(|k| k.label());
        v
    }

    pub fn fields_for(&self, kind: BackendKind) -> Vec<Field> {
        self.factories
            .get(&kind)
            .map(|f| f.fields())
            .unwrap_or_default()
    }

    pub fn build(&self, b: &Build) -> Result<Arc<dyn Vfs>> {
        let f = self
            .factories
            .get(&b.config.kind)
            .ok_or_else(|| Error::Config(format!("no backend for {}", b.config.kind.label())))?;
        f.build(b)
    }

    pub fn has(&self, kind: BackendKind) -> bool {
        self.factories.contains_key(&kind)
    }
}

/// An in-memory backend. The test double for the whole workspace, and the
/// implementation of "local vault" style scratch spaces.
#[derive(Debug, Default)]
pub struct MemoryProvider {
    id: String,
    files: parking_lot::RwLock<BTreeMap<String, Vec<u8>>>,
    dirs: parking_lot::RwLock<std::collections::BTreeSet<String>>,
}

impl MemoryProvider {
    pub fn new(id: impl Into<String>) -> Self {
        let mut dirs = std::collections::BTreeSet::new();
        dirs.insert(String::new());
        Self {
            id: id.into(),
            files: Default::default(),
            dirs: parking_lot::RwLock::new(dirs),
        }
    }

    /// Create every ancestor directory of a file path (not the path itself).
    fn ensure_parents(&self, path: &str) {
        let parent = crate::parent(path);
        self.ensure_chain(parent);
    }

    /// Create `path` and every directory above it.
    fn ensure_chain(&self, path: &str) {
        let mut dirs = self.dirs.write();
        let mut acc = String::new();
        for seg in path.split('/') {
            if seg.is_empty() {
                continue;
            }
            if !acc.is_empty() {
                acc.push('/');
            }
            acc.push_str(seg);
            dirs.insert(acc.clone());
        }
    }
}

impl Vfs for MemoryProvider {
    fn id(&self) -> &str {
        &self.id
    }
    fn kind(&self) -> BackendKind {
        BackendKind::Memory
    }
    fn caps(&self) -> Caps {
        Caps::posix()
    }

    fn list(&self, path: &str) -> Result<Vec<Entry>> {
        let prefix = if path.is_empty() {
            String::new()
        } else {
            format!("{}/", path.trim_end_matches('/'))
        };
        let dirs = self.dirs.read();
        if !dirs.contains(path) {
            return Err(Error::NotFound(path.to_string()));
        }
        let mut out = Vec::new();
        for d in dirs.iter() {
            if let Some(rest) = d.strip_prefix(&prefix) {
                if !rest.is_empty() && !rest.contains('/') {
                    out.push(Entry::dir(d));
                }
            }
        }
        for (p, data) in self.files.read().iter() {
            if let Some(rest) = p.strip_prefix(&prefix) {
                if !rest.is_empty() && !rest.contains('/') {
                    out.push(Entry::file(p, data.len() as u64));
                }
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    fn stat(&self, path: &str) -> Result<Entry> {
        if let Some(d) = self.files.read().get(path) {
            return Ok(Entry::file(path, d.len() as u64));
        }
        if self.dirs.read().contains(path) {
            return Ok(Entry::dir(path));
        }
        Err(Error::NotFound(path.to_string()))
    }

    fn create_dir(&self, path: &str) -> Result<()> {
        let p = path.trim_matches('/').to_string();
        self.ensure_chain(&p);
        Ok(())
    }

    fn read(&self, path: &str, offset: u64, len: Option<u64>) -> Result<Box<dyn Read + Send + '_>> {
        let files = self.files.read();
        let data = files
            .get(path)
            .ok_or_else(|| Error::NotFound(path.to_string()))?;
        let start = (offset as usize).min(data.len());
        let end = match len {
            Some(l) => (start + l as usize).min(data.len()),
            None => data.len(),
        };
        Ok(Box::new(Cursor::new(data[start..end].to_vec())))
    }

    fn write(
        &self,
        path: &str,
        src: &mut dyn Read,
        _size_hint: u64,
        cancel: &Cancel,
    ) -> Result<Entry> {
        let mut buf = Vec::new();
        src.read_to_end(&mut buf)?;
        cancel.check()?;
        self.ensure_parents(path);
        let size = buf.len() as u64;
        self.files.write().insert(path.to_string(), buf);
        let mut e = Entry::file(path, size);
        e.modified = omni_core::paths::now_unix();
        Ok(e)
    }

    fn delete(&self, path: &str) -> Result<()> {
        if self.files.write().remove(path).is_some() {
            return Ok(());
        }
        let mut dirs = self.dirs.write();
        if dirs.remove(path) {
            let prefix = format!("{}/", path.trim_end_matches('/'));
            let nested = dirs.iter().any(|d| d.starts_with(&prefix));
            if !nested {
                return Ok(());
            }
        }
        Err(Error::NotFound(path.to_string()))
    }

    fn rename(&self, from: &str, to: &str) -> Result<()> {
        let mut files = self.files.write();
        if let Some(data) = files.remove(from) {
            drop(files);
            self.ensure_parents(to);
            self.files.write().insert(to.to_string(), data);
            return Ok(());
        }
        drop(files);
        Err(Error::NotFound(from.to_string()))
    }

    fn space(&self) -> Result<Option<Space>> {
        let used: u64 = self.files.read().values().map(|v| v.len() as u64).sum();
        Ok(Some(Space::new(1 << 40, (1u64 << 40).saturating_sub(used))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mem() -> Arc<dyn Vfs> {
        Arc::new(MemoryProvider::new("mem"))
    }

    #[test]
    fn memory_provider_full_lifecycle() {
        let v = mem();
        let mut src = Cursor::new(b"hello world".to_vec());
        v.write("docs/a.txt", &mut src, 11, &Cancel::new()).unwrap();
        assert_eq!(v.stat("docs/a.txt").unwrap().size, 11);
        // parent dirs were created
        assert!(v.stat("docs").unwrap().is_dir);
        let names: Vec<String> = v.list("").unwrap().into_iter().map(|e| e.name).collect();
        assert_eq!(names, vec!["docs".to_string()]);
        let names: Vec<String> = v
            .list("docs")
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(names, vec!["a.txt".to_string()]);
    }

    #[test]
    fn ranged_read_is_respected() {
        let v = mem();
        let mut src = Cursor::new(b"0123456789".to_vec());
        v.write("f", &mut src, 10, &Cancel::new()).unwrap();
        let mut out = String::new();
        v.read("f", 3, Some(4)).unwrap().read_to_string(&mut out).unwrap();
        assert_eq!(out, "3456");
        let mut all = String::new();
        v.read("f", 0, None).unwrap().read_to_string(&mut all).unwrap();
        assert_eq!(all, "0123456789");
    }

    #[test]
    fn rename_and_delete() {
        let v = mem();
        let mut src = Cursor::new(b"x".to_vec());
        v.write("a", &mut src, 1, &Cancel::new()).unwrap();
        v.rename("a", "b/c").unwrap();
        assert!(v.stat("a").is_err());
        assert_eq!(v.stat("b/c").unwrap().size, 1);
        v.delete("b/c").unwrap();
        assert!(v.stat("b/c").is_err());
        assert!(v.delete("b/c").is_err());
    }

    #[test]
    fn config_helpers() {
        let mut c = ProviderConfig::new("p1", "My Drive", BackendKind::S3);
        c.options.insert("region".into(), "eu-west-1".into());
        c.options.insert("secure".into(), "yes".into());
        assert_eq!(c.required("region").unwrap(), "eu-west-1");
        assert!(c.required("bucket").is_err());
        assert_eq!(c.or("endpoint", "default"), "default");
        assert!(c.bool_opt("secure"));
        assert!(!c.bool_opt("missing"));
    }

    #[test]
    fn oauth_token_expiry_is_checked() {
        let mut c = Credentials::default();
        assert!(!c.token_valid());
        c.access_token = Some("t".into());
        assert!(c.token_valid()); // no expiry recorded
        c.expires_at = omni_core::paths::now_unix() + 10;
        assert!(!c.token_valid()); // within the 60s slack
        c.expires_at = omni_core::paths::now_unix() + 3600;
        assert!(c.token_valid());
    }
}

//! Persistence for provider configs and their secrets.
//!
//! Configs are plain JSON (`providers.json`). Secrets never go in there: they go
//! to `tokens/<id>.json` with owner-only permissions, and the file mode is set
//! before any bytes are written.

use omni_core::paths;
use omni_core::store::read_json;
use omni_core::{Error, Result};
use omni_vfs::{Credentials, ProviderConfig};
use std::path::{Path, PathBuf};

pub fn providers_path() -> PathBuf {
    paths::sub("providers.json")
}

pub fn token_path(id: &str) -> PathBuf {
    paths::tokens_dir().join(format!("{}.json", paths::safe_name(id)))
}

/// Every configured provider, in creation order.
pub fn load_providers() -> Vec<ProviderConfig> {
    read_json::<Vec<ProviderConfig>>(&providers_path())
        .ok()
        .flatten()
        .unwrap_or_default()
}

pub fn save_providers(list: &[ProviderConfig]) -> Result<()> {
    omni_core::store::write_json(&providers_path(), &list)
}

/// Insert or replace one provider by id.
pub fn save_provider(cfg: &ProviderConfig) -> Result<()> {
    let mut list = load_providers();
    match list.iter_mut().find(|p| p.id == cfg.id) {
        Some(slot) => *slot = cfg.clone(),
        None => list.push(cfg.clone()),
    }
    save_providers(&list)
}

pub fn delete_provider(id: &str) -> Result<()> {
    let mut list = load_providers();
    list.retain(|p| p.id != id);
    save_providers(&list)?;
    let _ = std::fs::remove_file(token_path(id));
    Ok(())
}

/// Write credentials with owner-only permissions where the OS supports it.
pub fn save_credentials(id: &str, creds: &Credentials) -> Result<()> {
    let path = token_path(id);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        let bytes = serde_json::to_vec_pretty(creds)?;
        let tmp = path.with_extension("tmp");
        {
            use std::io::Write;
            let mut f = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(true)
                .mode(0o600)
                .open(&tmp)?;
            f.write_all(&bytes)?;
            f.sync_all()?;
        }
        std::fs::rename(&tmp, &path)?;
        Ok(())
    }
    #[cfg(not(unix))]
    {
        omni_core::store::write_atomic(&path, &serde_json::to_vec_pretty(creds)?)?;
        Ok(())
    }
}

pub fn load_credentials(id: &str) -> Option<Credentials> {
    read_json::<Credentials>(&token_path(id)).ok().flatten()
}

/// Generate a stable, readable id from a name plus a counter.
pub fn next_id(name: &str, existing: &[String]) -> String {
    let slug = paths::safe_name(&name.to_lowercase());
    // `safe_name` maps an empty string to "_", which is a poor id, so treat
    // anything with no letters or digits as unnamed.
    let base = if slug.trim_matches('_').is_empty() {
        "backend".to_string()
    } else {
        slug
    };
    if !existing.contains(&base) {
        return base;
    }
    for n in 2..10_000 {
        let candidate = format!("{base}-{n}");
        if !existing.contains(&candidate) {
            return candidate;
        }
    }
    format!("{base}-{}", omni_core::paths::now_unix())
}

/// Is this the first run (no providers configured yet)?
pub fn is_first_run() -> bool {
    load_providers().is_empty()
}

/// Path shown in the UI for "where is my config".
pub fn config_display_path() -> String {
    providers_path().to_string_lossy().to_string()
}

/// Validate that a directory can be used as a pool member before persisting it.
pub fn check_writable_dir(p: &Path) -> Result<()> {
    if !p.exists() {
        return Err(Error::NotFound(p.to_string_lossy().to_string()));
    }
    if !p.is_dir() {
        return Err(Error::Invalid(format!(
            "{} is not a directory",
            p.display()
        )));
    }
    let probe = p.join(format!(".omni-probe-{}", std::process::id()));
    match std::fs::write(&probe, b"ok") {
        Ok(_) => {
            let _ = std::fs::remove_file(&probe);
            Ok(())
        }
        Err(e) => Err(Error::Invalid(format!(
            "cannot write to {}: {e}",
            p.display()
        ))),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_are_unique_and_readable() {
        let existing = vec!["my-drive".to_string()];
        assert_eq!(next_id("Other", &existing), "other");
        assert_eq!(next_id("My Drive", &existing), "my_drive");
        assert_eq!(
            next_id("My Drive", &["my_drive".to_string()]),
            "my_drive-2"
        );
        assert_eq!(next_id("", &[]), "backend");
    }

    #[test]
    fn providers_roundtrip() {
        let env = omni_core::testenv::TempData::new("omni-cfg");
        paths::ensure_dirs().unwrap();
        let mut c = ProviderConfig::new("p1", "Test", omni_vfs::BackendKind::Local);
        c.options.insert("root".into(), "/tmp".into());
        save_provider(&c).unwrap();
        let list = load_providers();
        assert_eq!(list.len(), 1);
        assert_eq!(list[0].name, "Test");
        // replacing rather than duplicating
        let mut c2 = c.clone();
        c2.name = "Renamed".into();
        save_provider(&c2).unwrap();
        assert_eq!(load_providers().len(), 1);
        assert_eq!(load_providers()[0].name, "Renamed");
        delete_provider("p1").unwrap();
        assert!(load_providers().is_empty());
        drop(env);
    }

    #[test]
    fn credentials_are_not_world_readable_on_unix() {
        let env = omni_core::testenv::TempData::new("omni-cred");
        paths::ensure_dirs().unwrap();
        let creds = Credentials::bare_password("u", "s3cret");
        save_credentials("acct", &creds).unwrap();
        let back = load_credentials("acct").unwrap();
        assert_eq!(back.password.as_deref(), Some("s3cret"));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(token_path("acct")).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "token file must be owner-only");
        }
        drop(env);
    }

    #[test]
    fn writable_dir_check_rejects_bad_paths() {
        assert!(check_writable_dir(Path::new("/definitely/not/here")).is_err());
        let d = std::env::temp_dir().join(format!("omni-wr-{}", std::process::id()));
        std::fs::create_dir_all(&d).unwrap();
        assert!(check_writable_dir(&d).is_ok());
        // the probe file must not be left behind
        let leftovers = std::fs::read_dir(&d).unwrap().count();
        assert_eq!(leftovers, 0);
        let _ = std::fs::remove_dir_all(&d);
    }
}

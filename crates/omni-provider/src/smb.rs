//! SMB / CIFS.
//!
//! SMB2 is a large binary protocol whose client also needs a Windows-compatible
//! NTLM/Kerberos session. Rather than ship a half-working one, this backend
//! refuses honestly and tells the user exactly how to reach the same share.
//!
//! On Linux: mount it with the kernel client, then add it here as a Local folder.
//! On Windows: map a drive letter, then add it here as a Local folder.

use omni_core::{Error, Result};
use omni_vfs::{BackendKind, BackendFactory, Build, Field, Vfs};
use std::sync::Arc;

pub struct SmbFactory;

impl BackendFactory for SmbFactory {
    fn kind(&self) -> BackendKind {
        BackendKind::Smb
    }

    fn fields(&self) -> Vec<Field> {
        vec![
            Field::text("host", "Server").required(),
            Field::text("share", "Share").required().help("e.g. documents"),
            Field::text("username", "Username"),
            Field::text("password", "Password").secret(),
        ]
    }

    fn build(&self, b: &Build) -> Result<Arc<dyn Vfs>> {
        // Validate the config so the message names the actual share.
        let host = b.config.required("host")?;
        let share = b.config.required("share")?;
        Err(Error::unsupported(
            "smb",
            format!(
                "native SMB2 client (share {share} on {host}); {}",
                mount_hint(host, share).join(" — ")
            ),
        ))
    }
}

/// The exact commands a user can run to mount this share themselves.
pub fn mount_hint(host: &str, share: &str) -> Vec<String> {
    if cfg!(windows) {
        vec![
            format!(r"Map it in Explorer: \\{host}\{share}"),
            format!(r"or: net use Z: \\{host}\{share} /user:DOMAIN\name"),
            "Then add Z: here as a Local folder".to_string(),
        ]
    } else if cfg!(target_os = "macos") {
        vec![
            format!("mount_smbfs //user@{host}/{share} ~/mnt/{share}"),
            format!("Then add ~/mnt/{share} here as a Local folder"),
        ]
    } else {
        vec![
            format!(
                "sudo mount -t cifs //{host}/{share} /mnt/{share} -o username=you,uid=$(id -u)"
            ),
            "Install cifs-utils first: sudo apt install cifs-utils".to_string(),
            format!("Then add /mnt/{share} here as a Local folder"),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn factory_explains_rather_than_pretends() {
        let f = SmbFactory;
        let mut cfg = omni_vfs::ProviderConfig::new("s", "S", BackendKind::Smb);
        cfg.options.insert("host".into(), "nas.local".into());
        cfg.options.insert("share".into(), "media".into());
        let b = Build {
            config: cfg,
            creds: Default::default(),
            cache_dir: std::env::temp_dir(),
        };
        let err = match f.build(&b) {
            Err(e) => e,
            Ok(_) => panic!("smb must not pretend to work"),
        };
        assert!(matches!(err, Error::Unsupported { .. }));
        let msg = err.to_string();
        assert!(msg.contains("nas.local"), "{msg}");
        assert!(msg.contains("media"), "{msg}");
    }

    #[test]
    fn hints_are_platform_specific() {
        let h = mount_hint("nas.local", "media");
        assert!(!h.is_empty());
        assert!(h.iter().any(|s| s.contains("nas.local") || s.contains("media")));
    }
}

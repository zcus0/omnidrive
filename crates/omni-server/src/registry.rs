//! Builds the backend registry from the crate that implements each one.
//!
//! One place, so adding a backend is a one-line change and the GUI's "add a
//! provider" list updates itself.

use omni_vfs::{BackendKind, Registry};

/// Every backend the build supports, wired up.
pub fn build() -> Registry {
    let mut r = Registry::new();
    for f in omni_provider::factories() {
        r.register(f);
    }
    r
}

/// Sequence used by the "add backend" wizard.
pub fn wizard_order() -> Vec<BackendKind> {
    use BackendKind as K;
    vec![
        K::Local,
        K::GoogleDrive,
        K::OneDrive,
        K::Dropbox,
        K::Box,
        K::S3,
        K::WebDav,
        K::Sftp,
        K::Ftp,
        K::Mega,
        K::Pcloud,
        K::Yandex,
        K::Icloud,
        K::Nextcloud,
        K::Synology,
        K::Smb,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registry_has_the_local_backend() {
        let r = build();
        assert!(r.has(BackendKind::Local), "local backend must always exist");
    }

    #[test]
    fn wizard_lists_local_first() {
        let order = wizard_order();
        assert_eq!(order[0], BackendKind::Local);
        assert_eq!(order.len(), order.iter().collect::<std::collections::HashSet<_>>().len());
    }
}

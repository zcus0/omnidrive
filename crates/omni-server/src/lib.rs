//! `omni-server` — the service layer every front end speaks to.
//!
//! The GUI, the CLI and the local HTTP API all call the same methods here, so
//! "script everything the GUI can do" is true by construction rather than by
//! effort. Everything blocking; the caller owns the thread.

pub mod config;
pub mod deps;
pub mod dto;
pub mod registry;
pub mod service;
pub mod service_ext;

pub use dto::*;
pub use service::Service;

/// Convert the internal capability struct to the wire format.
pub fn caps_dto(c: omni_vfs::Caps) -> CapsDto {
    CapsDto {
        server_side_copy: c.server_side_copy,
        ranged_read: c.ranged_read,
        resumable_upload: c.resumable_upload,
        empty_dirs: c.empty_dirs,
        native_hash: c.native_hash,
        cheap_rename: c.cheap_rename,
        reports_quota: c.reports_quota,
        rate_limited: c.rate_limited,
    }
}

/// Convert a space reading to the wire format.
pub fn space_dto(s: omni_vfs::Space) -> SpaceDto {
    SpaceDto {
        total: s.total,
        free: s.free,
        used: s.used,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caps_convert_field_for_field() {
        let c = omni_vfs::Caps::object_store();
        let d = caps_dto(c);
        assert!(d.resumable_upload);
        assert!(!d.empty_dirs, "object stores have no empty dirs");
        assert!(d.native_hash);
        assert!(!d.cheap_rename);
    }

    #[test]
    fn space_converts_with_the_used_total() {
        let d = space_dto(omni_vfs::Space::new(100, 40));
        assert_eq!(d.total, 100);
        assert_eq!(d.free, 40);
        assert_eq!(d.used, 60);
    }
}

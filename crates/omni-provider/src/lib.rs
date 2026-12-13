//! `omni-provider` — real storage backends.
//!
//! Every backend implements [`omni_vfs::Vfs`] and registers an
//! [`omni_vfs::BackendFactory`], so the rest of the app treats a Dropbox account
//! and a local folder identically.

pub mod ftp;
pub mod http;
pub mod local;
pub mod s3;
pub mod sftp;
pub mod smb;
pub mod webdav;

use std::sync::Arc;
use omni_vfs::BackendFactory;

/// Every backend this build supports, in the order the wizard shows them.
pub fn factories() -> Vec<Arc<dyn BackendFactory>> {
    vec![
        Arc::new(local::LocalFactory),
        Arc::new(webdav::WebDavFactory),
        Arc::new(s3::S3Factory),
        Arc::new(sftp::SftpFactory),
        Arc::new(ftp::FtpFactory),
        Arc::new(smb::SmbFactory),
    ]
}

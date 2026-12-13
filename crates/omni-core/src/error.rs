//! Error type shared by every OmniDrive crate.

use std::fmt;

/// Everything that can go wrong, in one enum the UI can render.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("io: {0}")]
    Io(#[from] std::io::Error),

    #[error("{kind}: {status} {url}")]
    Http {
        kind: String,
        status: u16,
        url: String,
    },

    #[error("network: {0}")]
    Network(String),

    #[error("auth: {0}")]
    Auth(String),

    #[error("not found: {0}")]
    NotFound(String),

    #[error("already exists: {0}")]
    Exists(String),

    #[error("invalid: {0}")]
    Invalid(String),

    #[error("unsupported on {backend}: {op}")]
    Unsupported { backend: String, op: String },

    #[error("config: {0}")]
    Config(String),

    #[error("crypto: {0}")]
    Crypto(String),

    #[error("quota exceeded: {0}")]
    Quota(String),

    #[error("cancelled")]
    Cancelled,

    #[error("disputed path: {0}")]
    Path(String),

    #[error("corrupt: {0}")]
    Corrupt(String),

    #[error("{0}")]
    Other(String),
}

impl Error {
    /// Stable machine-readable code so the UI can branch without matching text.
    pub fn code(&self) -> &'static str {
        match self {
            Error::Io(_) => "io",
            Error::Http { .. } => "http",
            Error::Network(_) => "network",
            Error::Auth(_) => "auth",
            Error::NotFound(_) => "not_found",
            Error::Exists(_) => "exists",
            Error::Invalid(_) => "invalid",
            Error::Unsupported { .. } => "unsupported",
            Error::Config(_) => "config",
            Error::Crypto(_) => "crypto",
            Error::Quota(_) => "quota",
            Error::Cancelled => "cancelled",
            Error::Path(_) => "path",
            Error::Corrupt(_) => "corrupt",
            Error::Other(_) => "other",
        }
    }

    /// Would retrying the same call later plausibly work?
    pub fn retryable(&self) -> bool {
        match self {
            Error::Io(e) => matches!(
                e.kind(),
                std::io::ErrorKind::Interrupted
                    | std::io::ErrorKind::WouldBlock
                    | std::io::ErrorKind::TimedOut
                    | std::io::ErrorKind::ConnectionReset
            ),
            Error::Http { status, .. } => *status == 429 || *status >= 500,
            Error::Network(_) => true,
            _ => false,
        }
    }

    pub fn invalid(msg: impl fmt::Display) -> Self {
        Error::Invalid(msg.to_string())
    }
    pub fn http(status: u16, url: impl Into<String>) -> Self {
        Error::Http {
            kind: "http".into(),
            status,
            url: url.into(),
        }
    }
    pub fn unsupported(backend: impl fmt::Display, op: impl fmt::Display) -> Self {
        Error::Unsupported {
            backend: backend.to_string(),
            op: op.to_string(),
        }
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Error::Corrupt(e.to_string())
    }
}

impl From<String> for Error {
    fn from(s: String) -> Self {
        Error::Other(s)
    }
}

impl From<&str> for Error {
    fn from(s: &str) -> Self {
        Error::Other(s.to_string())
    }
}

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn retryable_classification() {
        assert!(Error::http(503, "x").retryable());
        assert!(Error::http(429, "x").retryable());
        assert!(!Error::http(404, "x").retryable());
        assert!(!Error::Auth("nope".into()).retryable());
        assert!(Error::Network("reset".into()).retryable());
    }

    #[test]
    fn codes_are_stable() {
        assert_eq!(Error::NotFound("a".into()).code(), "not_found");
        assert_eq!(Error::Cancelled.code(), "cancelled");
        assert_eq!(
            Error::unsupported("smb", "list").code(),
            "unsupported"
        );
    }
}

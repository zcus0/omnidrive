//! Optional per-cluster encryption of stored bodies.
//!
//! Bodies are encrypted in chunks with AES-256-GCM so a file can be read without
//! pulling the whole thing, and the key never touches the config file — it is
//! derived from a passphrase with Argon2id, held only in memory.

use aes_gcm::aead::{Aead, KeyInit, OsRng};
use aes_gcm::{AeadCore, Aes256Gcm, Nonce};
use argon2::Argon2;
use omni_core::{Error, Result};

/// Overhead of one encrypted chunk: 12-byte nonce + 16-byte tag.
pub const CHUNK_OVERHEAD: u64 = 28;
/// Encrypt in 1 MiB chunks: big enough to be fast, small enough to stream.
pub const CHUNK: usize = 1024 * 1024;

/// A derived key, zeroed on drop.
pub struct Key([u8; 32]);

impl Key {
    pub fn derive(passphrase: &str, salt: &[u8]) -> Result<Self> {
        if passphrase.is_empty() {
            return Err(Error::Crypto("the passphrase is empty".into()));
        }
        let mut out = [0u8; 32];
        Argon2::default()
            .hash_password_into(passphrase.as_bytes(), salt, &mut out)
            .map_err(|e| Error::Crypto(format!("key derivation failed: {e}")))?;
        Ok(Self(out))
    }

    /// A random key, for a cluster that generates its own.
    pub fn random() -> Self {
        use rand::RngCore;
        let mut out = [0u8; 32];
        rand::thread_rng().fill_bytes(&mut out);
        Self(out)
    }

    fn cipher(&self) -> Aes256Gcm {
        Aes256Gcm::new_from_slice(&self.0).expect("32-byte key")
    }
}

impl Drop for Key {
    fn drop(&mut self) {
        // Best-effort wipe: keeps the key out of a crash dump.
        for b in self.0.iter_mut() {
            *b = 0;
        }
    }
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(<hidden>)")
    }
}

/// A random salt for key derivation, stored in the cluster config (not secret).
pub fn new_salt() -> [u8; 16] {
    let mut s = [0u8; 16];
    rand::RngCore::fill_bytes(&mut rand::thread_rng(), &mut s);
    s
}

/// Encrypt one chunk: `nonce || ciphertext`.
pub fn encrypt_chunk(key: &Key, plain: &[u8]) -> Result<Vec<u8>> {
    let cipher = key.cipher();
    let nonce = Aes256Gcm::generate_nonce(&mut OsRng);
    let ct = cipher
        .encrypt(&nonce, plain)
        .map_err(|e| Error::Crypto(format!("encrypt failed: {e}")))?;
    let mut out = Vec::with_capacity(nonce.len() + ct.len());
    out.extend_from_slice(nonce.as_slice());
    out.extend_from_slice(&ct);
    Ok(out)
}

/// Decrypt one chunk produced by [`encrypt_chunk`].
pub fn decrypt_chunk(key: &Key, blob: &[u8]) -> Result<Vec<u8>> {
    if blob.len() < 12 {
        return Err(Error::Corrupt("encrypted chunk is too short".into()));
    }
    let (nonce, ct) = blob.split_at(12);
    key.cipher()
        .decrypt(Nonce::from_slice(nonce), ct)
        .map_err(|_| {
            Error::Crypto("could not decrypt: wrong key, or the data was modified".into())
        })
}

/// Encrypt a whole body, returning chunk-framed output.
pub fn encrypt_body(key: &Key, plain: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(plain.len() + CHUNK_OVERHEAD as usize * 8);
    for chunk in plain.chunks(CHUNK) {
        let enc = encrypt_chunk(key, chunk)?;
        // Length prefix so chunks can be read back without the original size.
        out.extend_from_slice(&(enc.len() as u32).to_be_bytes());
        out.extend_from_slice(&enc);
    }
    Ok(out)
}

/// Reverse [`encrypt_body`].
pub fn decrypt_body(key: &Key, framed: &[u8]) -> Result<Vec<u8>> {
    let mut out = Vec::with_capacity(framed.len());
    let mut pos = 0usize;
    while pos + 4 <= framed.len() {
        let len = u32::from_be_bytes(framed[pos..pos + 4].try_into().unwrap()) as usize;
        pos += 4;
        if pos + len > framed.len() {
            return Err(Error::Corrupt("truncated encrypted body".into()));
        }
        out.extend_from_slice(&decrypt_chunk(key, &framed[pos..pos + len])?);
        pos += len;
    }
    Ok(out)
}

/// How many bytes an encrypted body of `plain` bytes will occupy.
pub fn encrypted_len(plain: u64) -> u64 {
    if plain == 0 {
        return CHUNK_OVERHEAD + 4;
    }
    let chunks = plain.div_ceil(CHUNK as u64);
    plain + chunks * (CHUNK_OVERHEAD + 4)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> Key {
        Key::derive("correct horse battery staple", b"0123456789abcdef").unwrap()
    }

    #[test]
    fn chunk_roundtrip() {
        let k = key();
        let plain = b"secret data 123";
        let enc = encrypt_chunk(&k, plain).unwrap();
        assert_ne!(&enc[12..], plain, "the plaintext must not be visible");
        assert_eq!(decrypt_chunk(&k, &enc).unwrap(), plain);
    }

    #[test]
    fn body_roundtrip_across_chunk_boundaries() {
        let k = key();
        let plain: Vec<u8> = (0..CHUNK * 2 + 500).map(|i| (i % 251) as u8).collect();
        let enc = encrypt_body(&k, &plain).unwrap();
        assert!(enc.len() as u64 >= plain.len() as u64);
        assert_eq!(decrypt_body(&k, &enc).unwrap(), plain);
    }

    #[test]
    fn the_wrong_passphrase_fails_loudly() {
        let k = key();
        let wrong = Key::derive("wrong passphrase", b"0123456789abcdef").unwrap();
        let enc = encrypt_chunk(&k, b"data").unwrap();
        let err = decrypt_chunk(&wrong, &enc).unwrap_err();
        assert!(err.to_string().contains("wrong key"), "{err}");
    }

    #[test]
    fn tampering_is_detected_not_ignored() {
        let k = key();
        let mut enc = encrypt_chunk(&k, b"important").unwrap();
        let last = enc.len() - 1;
        enc[last] ^= 0xff;
        assert!(decrypt_chunk(&k, &enc).is_err(), "GCM must reject a modified body");
    }

    #[test]
    fn a_truncated_body_is_an_error() {
        let k = key();
        assert!(decrypt_body(&k, &[0, 0, 0, 99]).is_err());
        assert!(decrypt_chunk(&k, &[1, 2, 3]).is_err());
    }

    #[test]
    fn every_chunk_gets_its_own_nonce() {
        let k = key();
        let a = encrypt_chunk(&k, b"same").unwrap();
        let b = encrypt_chunk(&k, b"same").unwrap();
        assert_ne!(a, b, "reusing a nonce would break GCM");
    }

    #[test]
    fn salts_differ() {
        assert_ne!(new_salt(), new_salt());
    }

    #[test]
    fn encrypted_len_is_an_upper_bound() {
        let k = key();
        for size in [0u64, 1, 100, CHUNK as u64, CHUNK as u64 + 1] {
            let plain = vec![7u8; size as usize];
            let enc = encrypt_body(&k, &plain).unwrap();
            assert!(
                enc.len() as u64 <= encrypted_len(size),
                "size {size}: {} > {}",
                enc.len(),
                encrypted_len(size)
            );
        }
    }

    #[test]
    fn the_key_does_not_leak_in_debug() {
        let k = key();
        assert_eq!(format!("{k:?}"), "Key(<hidden>)");
    }

    #[test]
    fn an_empty_passphrase_is_refused() {
        assert!(Key::derive("", b"salt").is_err());
    }
}

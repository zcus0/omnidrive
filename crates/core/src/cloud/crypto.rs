//! Fase 4: AES-256-GCM chunk encryption, key via Argon2id.
use crate::{OmniError, Result};
use aes_gcm::{aead::{Aead, KeyInit, OsRng}, AeadCore, Aes256Gcm, Key, Nonce};
use argon2::Argon2;
pub fn derive_key(password: &str, salt: &[u8; 16]) -> Result<[u8; 32]> { let mut k=[0u8;32]; Argon2::default().hash_password_into(password.as_bytes(), salt, &mut k).map_err(|e| OmniError::Crypto(e.to_string()))?; Ok(k) }
/// Output layout: nonce(12) || ciphertext+tag
pub fn encrypt_chunk(data: &[u8], key: &[u8; 32]) -> Result<Vec<u8>> { let c=Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key)); let n=Aes256Gcm::generate_nonce(&mut OsRng); let ct=c.encrypt(&n, data).map_err(|e| OmniError::Crypto(e.to_string()))?; let mut o=n.to_vec(); o.extend(ct); Ok(o) }
pub fn decrypt_chunk(blob: &[u8], key: &[u8; 32]) -> Result<Vec<u8>> { if blob.len()<12 {return Err(OmniError::Crypto("blob too short".into()));} let c=Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key)); c.decrypt(Nonce::from_slice(&blob[..12]), &blob[12..]).map_err(|e| OmniError::Crypto(e.to_string())) }
/// Encrypted filename: hex(nonce||ct) of the name, prefixed enc_
pub fn encrypt_name(name: &str, key: &[u8; 32]) -> Result<String> { Ok(format!("enc_{}", crate::hex_encode(&encrypt_chunk(name.as_bytes(), key)?))) }
pub fn decrypt_name(enc: &str, key: &[u8; 32]) -> Result<String> { let h=enc.strip_prefix("enc_").ok_or_else(||OmniError::Crypto("not an encrypted name".into()))?; let bytes=(0..h.len()).step_by(2).map(|i| u8::from_str_radix(&h[i..i+2],16).map_err(|e|OmniError::Crypto(e.to_string()))).collect::<Result<Vec<u8>>>()?; Ok(String::from_utf8(decrypt_chunk(&bytes,key)?).map_err(|e|OmniError::Crypto(e.to_string()))?) }
#[cfg(test)] mod tests { use super::*; #[test] fn roundtrip(){ let salt=[7u8;16]; let k=derive_key("correct horse",&salt).unwrap(); let ct=encrypt_chunk(b"secret data 123",&k).unwrap(); assert_ne!(&ct[12..],b"secret data 123"); assert_eq!(decrypt_chunk(&ct,&k).unwrap(),b"secret data 123"); let k2=derive_key("wrong",&salt).unwrap(); assert!(decrypt_chunk(&ct,&k2).is_err()); let n=encrypt_name("laporan.pdf",&k).unwrap(); assert!(n.starts_with("enc_")); assert_eq!(decrypt_name(&n,&k).unwrap(),"laporan.pdf"); } }

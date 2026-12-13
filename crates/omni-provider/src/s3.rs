//! S3 and every S3-compatible service (Wasabi, Backblaze B2, DigitalOcean
//! Spaces, Cloudflare R2, MinIO, Scaleway).
//!
//! AWS Signature V4 is implemented here, verified against the published AWS
//! test vectors.

use crate::http::{self, Client, Request as HttpRequest};
use hmac::{Hmac, Mac};
use omni_core::job::Cancel;
use omni_core::{Error, Result};
use omni_vfs::{BackendKind, BackendFactory, Build, Caps, Entry, Field, Space, Vfs};
use sha2::{Digest, Sha256};
use std::io::Read;
use std::sync::Arc;

type HmacSha256 = Hmac<Sha256>;

pub struct S3Factory;

impl BackendFactory for S3Factory {
    fn kind(&self) -> BackendKind {
        BackendKind::S3
    }

    fn fields(&self) -> Vec<Field> {
        vec![
            Field::text("bucket", "Bucket").required(),
            Field::text("region", "Region").required().default("us-east-1"),
            Field::text("endpoint", "Endpoint")
                .default("https://s3.amazonaws.com")
                .help("Change this for R2, B2, MinIO or any non-AWS S3"),
            Field::text("access_key", "Access key ID").required(),
            Field::text("secret_key", "Secret access key").required().secret(),
            Field::text("prefix", "Prefix").help("Optional folder inside the bucket"),
            {
                let mut f = Field::text("path_style", "Path-style URLs");
                f.default = Some("false".into());
                f.help = Some("Turn on for MinIO and most self-hosted servers".into());
                f
            },
        ]
    }

    fn build(&self, b: &Build) -> Result<Arc<dyn Vfs>> {
        let bucket = b.config.required("bucket")?.to_string();
        let region = b.config.or("region", "us-east-1");
        let endpoint = b
            .config
            .or("endpoint", "https://s3.amazonaws.com")
            .trim_end_matches('/')
            .to_string();
        let access = b
            .creds
            .username
            .clone()
            .or_else(|| b.config.opt("access_key").map(|s| s.into()))
            .filter(|s: &String| !s.is_empty())
            .ok_or_else(|| Error::Auth("S3 needs an access key id".into()))?;
        let secret = b
            .creds
            .password
            .clone()
            .or_else(|| b.config.opt("secret_key").map(|s| s.into()))
            .filter(|s: &String| !s.is_empty())
            .ok_or_else(|| Error::Auth("S3 needs a secret access key".into()))?;
        Ok(Arc::new(S3 {
            id: b.config.id.clone(),
            bucket,
            region,
            endpoint,
            access,
            secret,
            prefix: omni_core::hash::normalize_path(b.config.opt("prefix").unwrap_or(""))?,
            path_style: b.config.bool_opt("path_style"),
            read_only: b.config.read_only,
            client: Client::default(),
        }))
    }
}

pub struct S3 {
    id: String,
    bucket: String,
    region: String,
    endpoint: String,
    access: String,
    secret: String,
    prefix: String,
    /// MinIO and friends need `endpoint/bucket/key`, AWS wants `bucket.endpoint/key`.
    path_style: bool,
    read_only: bool,
    client: Client,
}

impl std::fmt::Debug for S3 {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("S3")
            .field("bucket", &self.bucket)
            .field("region", &self.region)
            .field("endpoint", &self.endpoint)
            .finish()
    }
}

/// Canonical AWS URI encoding: every byte except unreserved and `/`.
pub fn uri_encode(s: &str, encode_slash: bool) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.as_bytes() {
        let safe = b.is_ascii_alphanumeric()
            || matches!(b, b'-' | b'_' | b'.' | b'~')
            || (!encode_slash && *b == b'/');
        if safe {
            out.push(*b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

fn hmac(key: &[u8], data: &[u8]) -> Vec<u8> {
    let mut m = HmacSha256::new_from_slice(key).expect("HMAC accepts any key length");
    m.update(data);
    m.finalize().into_bytes().to_vec()
}

fn sha256_hex(data: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(data);
    omni_core::hash::hex(&h.finalize())
}

/// The AWS SigV4 signature for one request.
///
/// Returns `(authorization_header, x_amz_date)`.
#[allow(clippy::too_many_arguments)]
pub fn sign_v4(
    method: &str,
    host: &str,
    canonical_uri: &str,
    canonical_query: &str,
    headers_to_sign: &[(String, String)],
    payload_hash: &str,
    access_key: &str,
    secret_key: &str,
    region: &str,
    service: &str,
    amz_date: &str,
) -> String {
    // Headers must be lowercased, trimmed and sorted for the canonical request.
    let mut hs: Vec<(String, String)> = headers_to_sign
        .iter()
        .map(|(k, v)| (k.to_ascii_lowercase(), v.trim().to_string()))
        .filter(|(k, _)| !k.is_empty())
        .collect();
    hs.push(("host".into(), host.into()));
    hs.push(("x-amz-content-sha256".into(), payload_hash.into()));
    hs.push(("x-amz-date".into(), amz_date.into()));
    hs.sort();

    let canonical_headers: String = hs.iter().map(|(k, v)| format!("{k}:{v}\n")).collect();
    let signed_headers: String = hs
        .iter()
        .map(|(k, _)| k.as_str())
        .collect::<Vec<_>>()
        .join(";");

    let canonical_request = format!(
        "{method}\n{canonical_uri}\n{canonical_query}\n{canonical_headers}\n{signed_headers}\n{payload_hash}"
    );

    let date = &amz_date[..8];
    let scope = format!("{date}/{region}/{service}/aws4_request");
    let string_to_sign = format!(
        "AWS4-HMAC-SHA256\n{amz_date}\n{scope}\n{}",
        sha256_hex(canonical_request.as_bytes())
    );

    let k_date = hmac(format!("AWS4{secret_key}").as_bytes(), date.as_bytes());
    let k_region = hmac(&k_date, region.as_bytes());
    let k_service = hmac(&k_region, service.as_bytes());
    let k_signing = hmac(&k_service, b"aws4_request");
    let signature = omni_core::hash::hex(&hmac(&k_signing, string_to_sign.as_bytes()));

    format!(
        "AWS4-HMAC-SHA256 Credential={access_key}/{scope}, SignedHeaders={signed_headers}, Signature={signature}"
    )
}

/// Sort query parameters the way SigV4 requires.
pub fn canonical_query(params: &[(String, String)]) -> String {
    let mut v: Vec<(String, String)> = params
        .iter()
        .map(|(k, val)| (uri_encode(k, true), uri_encode(val, true)))
        .collect();
    v.sort();
    v.iter()
        .map(|(k, val)| format!("{k}={val}"))
        .collect::<Vec<_>>()
        .join("&")
}

/// Minimal XML reader for the two list/error documents S3 returns.
pub fn xml_values(xml: &str, tag: &str) -> Vec<String> {
    let open = format!("<{tag}>");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(i) = rest.find(&open) {
        let after = &rest[i + open.len()..];
        let Some(j) = after.find(&close) else { break };
        out.push(xml_unescape(after[..j].trim()));
        rest = &after[j + close.len()..];
    }
    out
}

pub fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

impl S3 {
    fn host(&self) -> String {
        http::host_of(&self.endpoint)
    }

    fn base_url(&self) -> String {
        if self.path_style {
            format!("{}/{}", self.endpoint, self.bucket)
        } else {
            let host = self.host();
            let scheme = if self.endpoint.starts_with("http://") {
                "http"
            } else {
                "https"
            };
            format!("{scheme}://{}.{}", self.bucket, host)
        }
    }

    /// The object key for a remote path, with the configured prefix applied.
    fn key_for(&self, path: &str) -> String {
        let rel = omni_core::hash::normalize_path(path).unwrap_or_default();
        if self.prefix.is_empty() {
            rel
        } else if rel.is_empty() {
            self.prefix.clone()
        } else {
            format!("{}/{}", self.prefix, rel)
        }
    }

    /// Build and sign a request against `key`.
    fn signed(
        &self,
        method: &str,
        key: &str,
        query: &[(String, String)],
        body: Option<Vec<u8>>,
        extra_headers: Vec<(String, String)>,
    ) -> HttpRequest {
        let base = self.base_url();
        let canonical_uri = if key.is_empty() {
            "/".to_string()
        } else {
            format!("/{}", uri_encode(key, false))
        };
        let mut url = format!("{base}{canonical_uri}");
        let q = canonical_query(query);
        if !q.is_empty() {
            url.push('?');
            url.push_str(&q);
        }
        let payload_hash = match &body {
            Some(b) => sha256_hex(b),
            None => sha256_hex(b""),
        };
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let amz_date = amz_date(now);
        let auth = sign_v4(
            method,
            &self.host(),
            &canonical_uri,
            &q,
            &extra_headers,
            &payload_hash,
            &self.access,
            &self.secret,
            &self.region,
            "s3",
            &amz_date,
        );
        let mut req = HttpRequest::new(method, url)
            .header("Host", self.host())
            .header("x-amz-date", amz_date)
            .header("x-amz-content-sha256", payload_hash)
            .header("Authorization", auth);
        for (k, v) in extra_headers {
            req = req.header(&k, v);
        }
        if let Some(b) = body {
            req = req.body(b);
        }
        req
    }

    fn guard_write(&self) -> Result<()> {
        if self.read_only {
            return Err(Error::Auth(format!("backend '{}' is read-only", self.id)));
        }
        Ok(())
    }

    /// List one delimiter level below `prefix`.
    fn list_page(&self, prefix: &str, token: Option<&str>) -> Result<(Vec<Entry>, Option<String>)> {
        let mut q = vec![
            ("list-type".to_string(), "2".to_string()),
            ("delimiter".to_string(), "/".to_string()),
            ("max-keys".to_string(), "1000".to_string()),
        ];
        if !prefix.is_empty() {
            q.push(("prefix".to_string(), prefix.to_string()));
        }
        if let Some(t) = token {
            q.push(("continuation-token".to_string(), t.to_string()));
        }
        let req = self.signed("GET", "", &q, None, vec![]);
        let resp = self.client.send(&req)?;
        if resp.status == 404 {
            return Err(Error::NotFound(format!("bucket '{}'", self.bucket)));
        }
        let resp = resp.ok()?;
        let xml = resp.text();

        let mut out = Vec::new();
        // CommonPrefixes are the sub-directories.
        for chunk in xml.split("<CommonPrefixes>").skip(1) {
            if let Some(end) = chunk.find("</CommonPrefixes>") {
                let block = &chunk[..end];
                if let Some(p) = xml_values(block, "Prefix").first() {
                    if let Some((dir, _)) = strip_prefix_and_slash(p, prefix) {
                        if dir.is_empty() {
                            continue;
                        }
                        let mut e = Entry::dir(&strip_prefix(p, &self.prefix));
                        e.name = dir.to_string();
                        e.path = join_key(&self.prefix, p);
                        out.push(e);
                    }
                }
            }
        }
        // <Contents> are the files.
        for chunk in xml.split("<Contents>").skip(1) {
            if let Some(end) = chunk.find("</Contents>") {
                let block = &chunk[..end];
                let Some(key) = xml_values(block, "Key").into_iter().next() else {
                    continue;
                };
                if &key == &format!("{prefix}/") || key == prefix {
                    continue;
                }
                // With a delimiter, an entry ending in `/` is a pseudo directory.
                if key.ends_with('/') {
                    continue;
                }
                let size = xml_values(block, "Size")
                    .first()
                    .and_then(|s| s.parse::<u64>().ok())
                    .unwrap_or(0);
                let modified = xml_values(block, "LastModified")
                    .first()
                    .and_then(|s| omni_core::hash::parse_http_date(s))
                    .unwrap_or(0);
                let mut e = Entry::file(&join_key(&self.prefix, &key), size);
                e.modified = modified;
                e.name = key.rsplit('/').next().unwrap_or(&key).to_string();
                if let Some((_, rest)) = strip_prefix_and_slash(&key, prefix) {
                    e.path = join_key(&self.prefix, &key);
                    let _ = rest;
                }
                out.push(e);
            }
        }
        let next = xml_values(&xml, "NextContinuationToken").into_iter().next();
        Ok((out, next))
    }
}

/// "a/b/" against prefix "a/" -> ("b", "b/")
fn strip_prefix_and_slash<'a>(key: &'a str, prefix: &str) -> Option<(&'a str, &'a str)> {
    let rest = if prefix.is_empty() {
        key
    } else {
        key.strip_prefix(prefix)?
    };
    let rest = rest.strip_prefix('/').unwrap_or(rest);
    let name = rest.trim_end_matches('/');
    Some((name, rest))
}

fn strip_prefix(key: &str, prefix: &str) -> String {
    if prefix.is_empty() {
        return key.to_string();
    }
    key.strip_prefix(&format!("{}/", prefix))
        .unwrap_or(key)
        .to_string()
}

fn join_key(prefix: &str, key: &str) -> String {
    let k = strip_prefix(key, prefix);
    k.trim_end_matches('/').to_string()
}

/// `YYYYMMDDTHHMMSSZ`
pub fn amz_date(unix: u64) -> String {
    let (y, m, d) = omni_core::hash::civil_from_days((unix / 86_400) as i64);
    let rem = unix % 86_400;
    format!(
        "{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

impl Vfs for S3 {
    fn id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> BackendKind {
        BackendKind::S3
    }

    fn caps(&self) -> Caps {
        Caps::object_store()
    }

    fn list(&self, path: &str) -> Result<Vec<Entry>> {
        let rel = omni_core::hash::normalize_path(path)?;
        let prefix = if rel.is_empty() {
            self.prefix.clone()
        } else {
            self.key_for(&rel)
        };
        let mut out = Vec::new();
        let mut token: Option<String> = None;
        // Cap at 20 pages so a huge bucket cannot stall the UI thread.
        for _ in 0..20 {
            let (mut page, next) = self.list_page(&prefix, token.as_deref())?;
            out.append(&mut page);
            match next {
                Some(t) => token = Some(t),
                None => break,
            }
        }
        out.sort_by(|a, b| match (a.is_dir, b.is_dir) {
            (true, false) => std::cmp::Ordering::Less,
            (false, true) => std::cmp::Ordering::Greater,
            _ => a.name.cmp(&b.name),
        });
        Ok(out)
    }

    fn stat(&self, path: &str) -> Result<Entry> {
        let rel = omni_core::hash::normalize_path(path)?;
        if rel.is_empty() {
            return Ok(Entry::dir(""));
        }
        let key = self.key_for(&rel);
        let req = self.signed("HEAD", &key, &[], None, vec![]);
        let resp = self.client.send(&req)?;
        if resp.status == 404 {
            // Could be a virtual directory: check for any child object.
            let prefix = format!("{key}/");
            let (children, _) = self.list_page(&prefix, None)?;
            if !children.is_empty() {
                return Ok(Entry::dir(rel.as_str()));
            }
            return Err(Error::NotFound(rel));
        }
        if !(200..300).contains(&resp.status) {
            return Err(Error::http(resp.status, req.url));
        }
        let size = resp
            .header("content-length")
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0);
        let modified = resp
            .header("last-modified")
            .and_then(omni_core::hash::parse_http_date)
            .unwrap_or(0);
        let mut e = Entry::file(&rel, size);
        e.modified = modified;
        e.hash = resp
            .header("etag")
            .map(|v| v.trim_matches('"').to_string())
            .filter(|v| !v.is_empty() && !v.contains('-'));
        Ok(e)
    }

    fn create_dir(&self, path: &str) -> Result<()> {
        // Object stores have no directories: write the conventional marker key.
        self.guard_write()?;
        let rel = omni_core::hash::normalize_path(path)?;
        if rel.is_empty() {
            return Ok(());
        }
        let key = format!("{}/", self.key_for(&rel));
        let req = self.signed(
            "PUT",
            &key,
            &[],
            Some(Vec::new()),
            vec![("Content-Length".into(), "0".into())],
        );
        let resp = self.client.send(&req)?;
        resp.ok()?;
        Ok(())
    }

    fn read(&self, path: &str, offset: u64, len: Option<u64>) -> Result<Box<dyn Read + Send + '_>> {
        let rel = omni_core::hash::normalize_path(path)?;
        let key = self.key_for(&rel);
        let req = self.signed("GET", &key, &[], None, vec![]);
        let range = (offset > 0 || len.is_some()).then(|| match len {
            Some(l) => format!("bytes={offset}-{}", offset + l - 1),
            None => format!("bytes={offset}-"),
        });
        let headers = req.headers.clone();
        let stream = self.client.get_stream(&req.url, &headers, range)?;
        Ok(stream)
    }

    fn write(
        &self,
        path: &str,
        src: &mut dyn Read,
        size_hint: u64,
        cancel: &Cancel,
    ) -> Result<Entry> {
        self.guard_write()?;
        let rel = omni_core::hash::normalize_path(path)?;
        if rel.is_empty() {
            return Err(Error::Invalid("cannot write to the bucket root".into()));
        }
        let key = self.key_for(&rel);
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
        let len = body.len();
        let req = self.signed(
            "PUT",
            &key,
            &[],
            Some(body),
            vec![("Content-Length".into(), len.to_string())],
        );
        let resp = self.client.send(&req)?;
        if !(200..300).contains(&resp.status) {
            return Err(Error::http(resp.status, req.url));
        }
        self.stat(&rel)
    }

    fn delete(&self, path: &str) -> Result<()> {
        self.guard_write()?;
        let rel = omni_core::hash::normalize_path(path)?;
        let key = self.key_for(&rel);
        let req = self.signed("DELETE", &key, &[], None, vec![]);
        let resp = self.client.send(&req)?;
        // S3 reports 204 for a delete whether or not the key existed.
        if (200..300).contains(&resp.status) || resp.status == 404 {
            return Ok(());
        }
        Err(Error::http(resp.status, req.url))
    }

    fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.guard_write()?;
        let a = omni_core::hash::normalize_path(from)?;
        let b = omni_core::hash::normalize_path(to)?;
        let src_key = self.key_for(&a);
        let dst_key = self.key_for(&b);
        let copy_source = format!(
            "/{}/{}",
            self.bucket,
            uri_encode(&src_key, false).trim_start_matches('/')
        );
        let req = self.signed(
            "PUT",
            &dst_key,
            &[],
            Some(Vec::new()),
            vec![("x-amz-copy-source".into(), copy_source)],
        );
        let resp = self.client.send(&req)?;
        if !(200..300).contains(&resp.status) {
            // A copy can "succeed" with 200 while carrying an error document.
            let body = resp.text();
            if body.contains("<Error>") {
                return Err(Error::Other(
                    xml_values(&body, "Message")
                        .into_iter()
                        .next()
                        .unwrap_or(body),
                ));
            }
            return Err(Error::http(resp.status, req.url));
        }
        self.delete(&a)
    }

    fn copy(&self, from: &str, to: &str) -> Result<Entry> {
        self.guard_write()?;
        let a = omni_core::hash::normalize_path(from)?;
        let b = omni_core::hash::normalize_path(to)?;
        let src_key = self.key_for(&a);
        let dst_key = self.key_for(&b);
        let copy_source = format!(
            "/{}/{}",
            self.bucket,
            uri_encode(&src_key, false).trim_start_matches('/')
        );
        let req = self.signed(
            "PUT",
            &dst_key,
            &[],
            Some(Vec::new()),
            vec![("x-amz-copy-source".into(), copy_source)],
        );
        let resp = self.client.send(&req)?;
        if !(200..300).contains(&resp.status) {
            return Err(Error::http(resp.status, req.url));
        }
        self.stat(&b)
    }

    fn space(&self) -> Result<Option<Space>> {
        // No quota API; report what the bucket holds via a cheap HEAD.
        let req = self.signed("HEAD", "", &[], None, vec![]);
        match self.client.send(&req) {
            Ok(r) if (200..300).contains(&r.status) => Ok(None),
            _ => Ok(None),
        }
    }

    fn label(&self) -> String {
        format!("{}:{}", self.bucket, self.prefix)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The canonical example from the AWS SigV4 documentation.
    #[test]
    fn sigv4_matches_the_aws_test_vector() {
        let auth = sign_v4(
            "GET",
            "examplebucket.s3.amazonaws.com",
            "/test.txt",
            "",
            &[(
                "Range".to_string(),
                "bytes=0-9".to_string(),
            )],
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855",
            "AKIAIOSFODNN7EXAMPLE",
            "wJalrXUtnFEMI/K7MDENG/bPxRfiCYEXAMPLEKEY",
            "us-east-1",
            "s3",
            "20130524T000000Z",
        );
        // Reproduces the documented signature for GET Object with a Range header.
        assert!(
            auth.contains("Signature=f0e8bdb87c964420e857bd35b5d6ed310bd44f0170aba48dd91039c6036bdb41"),
            "got {auth}"
        );
        assert!(auth.starts_with("AWS4-HMAC-SHA256 Credential=AKIAIOSFODNN7EXAMPLE/20130524/us-east-1/s3/aws4_request"));
        assert!(auth.contains("SignedHeaders=host;range;x-amz-content-sha256;x-amz-date"));
    }

    #[test]
    fn uri_encoding_follows_the_aws_rules() {
        assert_eq!(uri_encode("a b", true), "a%20b");
        assert_eq!(uri_encode("/a/b", false), "/a/b");
        assert_eq!(uri_encode("/a/b", true), "%2Fa%2Fb");
        assert_eq!(uri_encode("~-._", true), "~-._");
        assert_eq!(uri_encode("ü", true), "%C3%BC");
    }

    #[test]
    fn canonical_query_sorts_and_encodes() {
        let q = canonical_query(&[
            ("prefix".into(), "a b".into()),
            ("max-keys".into(), "1000".into()),
            ("delimiter".into(), "/".into()),
        ]);
        assert_eq!(q, "delimiter=%2F&max-keys=1000&prefix=a%20b");
    }

    #[test]
    fn amz_date_formatting() {
        // 2013-05-24T00:00:00Z
        assert_eq!(amz_date(1_369_353_600), "20130524T000000Z");
    }

    #[test]
    fn list_xml_parsing() {
        let xml = r#"<?xml version="1.0"?>
<ListBucketResult>
  <Contents><Key>photos/a.jpg</Key><Size>2048</Size>
    <LastModified>2024-01-02T03:04:05.000Z</LastModified></Contents>
  <Contents><Key>photos/b.jpg</Key><Size>10</Size></Contents>
  <CommonPrefixes><Prefix>photos/2024/</Prefix></CommonPrefixes>
  <NextContinuationToken>tok123</NextContinuationToken>
</ListBucketResult>"#;
        assert_eq!(xml_values(xml, "Key").len(), 2);
        assert_eq!(
            xml_values(xml, "Size").first().map(|s| s.as_str()),
            Some("2048")
        );
        assert_eq!(
            xml_values(xml, "NextContinuationToken").first().map(|s| s.as_str()),
            Some("tok123")
        );
        assert_eq!(
            xml_values(xml, "Prefix").first().map(|s| s.as_str()),
            Some("photos/2024/")
        );
    }

    #[test]
    fn xml_unescaping() {
        assert_eq!(xml_unescape("a &amp; b &lt;x&gt;"), "a & b <x>");
    }

    #[test]
    fn key_joins_with_prefix() {
        assert_eq!(join_key("", "a/b.txt"), "a/b.txt");
        assert_eq!(join_key("pre", "pre/a/b.txt"), "a/b.txt");
        assert_eq!(join_key("pre", "pre/x"), "x");
        assert_eq!(strip_prefix("pre/a", "pre"), "a");
    }

    #[test]
    fn path_style_url_shape() {
        let s3 = S3 {
            id: "s".into(),
            bucket: "b".into(),
            region: "us-east-1".into(),
            endpoint: "http://localhost:9000".into(),
            access: "a".into(),
            secret: "s".into(),
            prefix: String::new(),
            path_style: true,
            read_only: false,
            client: Client::default(),
        };
        assert_eq!(s3.base_url(), "http://localhost:9000/b");
        let v = S3 {
            path_style: false,
            endpoint: "https://s3.amazonaws.com".into(),
            ..s3
        };
        assert_eq!(v.base_url(), "https://b.s3.amazonaws.com");
    }

    #[test]
    fn factory_requires_credentials() {
        let f = S3Factory;
        let mut cfg = omni_vfs::ProviderConfig::new("s", "S", BackendKind::S3);
        cfg.options.insert("bucket".into(), "b".into());
        let b = Build {
            config: cfg.clone(),
            creds: Default::default(),
            cache_dir: std::env::temp_dir(),
        };
        assert!(matches!(f.build(&b), Err(Error::Auth(_))));
        let b = Build {
            config: cfg,
            creds: omni_vfs::Credentials::bare_password("AKIA", "secret"),
            cache_dir: std::env::temp_dir(),
        };
        assert!(f.build(&b).is_ok());
    }
}

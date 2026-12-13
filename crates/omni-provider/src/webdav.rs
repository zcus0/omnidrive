//! WebDAV (RFC 4918), the protocol behind Nextcloud, ownCloud, Synology,
//! Box, SharePoint and most NAS boxes.
//!
//! The XML parser is hand-written for the subset WebDAV uses — a full XML
//! dependency would be several hundred kilobytes for one element type.

use crate::http::{self, Client, Request as HttpRequest};
use omni_core::job::Cancel;
use omni_core::{Error, Result};
use omni_vfs::{
    BackendKind, BackendFactory, Build, Caps, Entry, Field, FieldKind, Space, Vfs,
};
use std::io::Read;
use std::sync::Arc;

pub struct WebDavFactory;

impl BackendFactory for WebDavFactory {
    fn kind(&self) -> BackendKind {
        BackendKind::WebDav
    }

    fn fields(&self) -> Vec<Field> {
        vec![
            Field::text("url", "Server URL")
                .required()
                .help("e.g. https://cloud.example.com/remote.php/dav/files/me"),
            {
                let mut f = Field::text("username", "Username").required();
                f.kind = FieldKind::Text;
                f
            },
            Field::text("password", "Password").required().secret(),
            Field::text("base_path", "Subfolder")
                .help("Optional path inside the account; blank means the root"),
        ]
    }

    fn build(&self, b: &Build) -> Result<Arc<dyn Vfs>> {
        let url = b.config.required("url")?.trim_end_matches('/').to_string();
        if !url.starts_with("http://") && !url.starts_with("https://") {
            return Err(Error::Config("the URL must start with http:// or https://".into()));
        }
        let user = b
            .creds
            .username
            .clone()
            .or_else(|| b.config.opt("username").map(|s| s.to_string()))
            .unwrap_or_default();
        let pass = b.creds.password.clone().unwrap_or_default();
        if user.is_empty() || pass.is_empty() {
            return Err(Error::Auth("WebDAV needs a username and password".into()));
        }
        let base = omni_core::hash::normalize_path(b.config.opt("base_path").unwrap_or(""))?;
        Ok(Arc::new(WebDav {
            id: b.config.id.clone(),
            url,
            user,
            pass,
            base,
            read_only: b.config.read_only,
            client: Client::default(),
        }))
    }
}

pub struct WebDav {
    id: String,
    /// Server root, no trailing slash.
    url: String,
    user: String,
    pass: String,
    /// Subfolder inside the account, "" for the root.
    base: String,
    read_only: bool,
    client: Client,
}

impl std::fmt::Debug for WebDav {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("WebDav")
            .field("id", &self.id)
            .field("url", &self.url)
            .field("base", &self.base)
            .finish()
    }
}

impl WebDav {
    fn auth(&self) -> String {
        http::basic_auth(&self.user, &self.pass)
    }

    /// Full URL for a remote path, with the configured base folder applied.
    fn url_for(&self, path: &str) -> String {
        let rel = omni_core::hash::normalize_path(path).unwrap_or_default();
        let joined = if self.base.is_empty() {
            rel
        } else if rel.is_empty() {
            self.base.clone()
        } else {
            format!("{}/{}", self.base, rel)
        };
        let mut u = http::join_url(&self.url, "");
        if !joined.is_empty() {
            u = format!("{u}/{}", http::encode_path(&joined));
        }
        // A directory URL must end with a slash or many servers redirect.
        u
    }

    fn request(&self, method: &str, path: &str) -> HttpRequest {
        HttpRequest::new(method, self.url_for(path))
            .header("Authorization", self.auth())
    }

    fn guard_write(&self) -> Result<()> {
        if self.read_only {
            return Err(Error::Auth(format!("backend '{}' is read-only", self.id)));
        }
        Ok(())
    }
}

impl Vfs for WebDav {
    fn id(&self) -> &str {
        &self.id
    }

    fn kind(&self) -> BackendKind {
        BackendKind::WebDav
    }

    fn caps(&self) -> Caps {
        Caps {
            server_side_copy: true,
            ranged_read: true,
            resumable_upload: false,
            empty_dirs: true,
            native_hash: false,
            cheap_rename: true,
            atomic_move: true,
            case_sensitive: true,
            reports_quota: false,
            rate_limited: false,
        }
    }

    fn list(&self, path: &str) -> Result<Vec<Entry>> {
        let body = br#"<?xml version="1.0"?>
<d:propfind xmlns:d="DAV:">
  <d:prop>
    <d:displayname/>
    <d:getcontentlength/>
    <d:getlastmodified/>
    <d:resourcetype/>
    <d:getcontenttype/>
  </d:prop>
</d:propfind>"#;
        let mut req = self
            .request("PROPFIND", path)
            .header("Depth", "1")
            .header("Content-Type", "application/xml; charset=utf-8")
            .body(body.to_vec());
        if !req.url.ends_with('/') {
            req.url.push('/');
        }
        let resp = self.client.send(&req)?;
        if resp.status == 404 {
            return Err(Error::NotFound(path.to_string()));
        }
        let resp = resp.ok()?;
        let items = parse_multistatus(&resp.text())?;
        let self_path = omni_core::hash::normalize_path(path).unwrap_or_default();
        Ok(items
            .into_iter()
            .filter(|i| {
                let href = i.href.trim_end_matches('/');
                if href.is_empty() {
                    return false;
                }
                // Drop the entry that describes this collection itself.
                let leaf = href.rsplit('/').next().unwrap_or("");
                let leaf = percent_decode(leaf).unwrap_or_else(|_| leaf.to_string());
                leaf != self_path.rsplit('/').next().unwrap_or("") || !self_path.is_empty()
                    && !href.ends_with(&self_path)
                    && leaf != self_path
            })
            .map(|i| entry_from_dav(i, self.base.as_str()))
            .collect())
    }

    fn stat(&self, path: &str) -> Result<Entry> {
        let body = br#"<?xml version="1.0"?>
<d:propfind xmlns:d="DAV:"><d:prop>
  <d:displayname/><d:getcontentlength/><d:getlastmodified/><d:resourcetype/>
</d:prop></d:propfind>"#;
        let mut req = self
            .request("PROPFIND", path)
            .header("Depth", "0")
            .header("Content-Type", "application/xml; charset=utf-8")
            .body(body.to_vec());
        if !req.url.ends_with('/') && req.url.ends_with(&http::encode_path(path)) {
            // Depth 0 works on both, so leave the URL alone.
            let _ = &mut req;
        }
        let resp = self.client.send(&req)?;
        if resp.status == 404 {
            return Err(Error::NotFound(path.to_string()));
        }
        let resp = resp.ok()?;
        parse_multistatus(&resp.text())?
            .into_iter()
            .next()
            .map(|i| entry_from_dav(i, &self.base))
            .ok_or_else(|| Error::NotFound(path.to_string()))
    }

    fn create_dir(&self, path: &str) -> Result<()> {
        self.guard_write()?;
        let mut req = self.request("MKCOL", path);
        if !req.url.ends_with('/') {
            req.url.push('/');
        }
        let resp = self.client.send(&req)?;
        // 405 = already there, which is fine for an idempotent create.
        if (200..300).contains(&resp.status) || resp.status == 405 {
            Ok(())
        } else {
            Err(Error::http(resp.status, req.url))
        }
    }

    fn read(&self, path: &str, offset: u64, len: Option<u64>) -> Result<Box<dyn Read + Send + '_>> {
        let req = self.request("GET", path);
        let range = (offset > 0 || len.is_some()).then(|| {
            let to = len.map(|l| offset + l - 1);
            match to {
                Some(t) => format!("bytes={offset}-{t}"),
                None => format!("bytes={offset}-"),
            }
        });
        let headers = vec![("Authorization".to_string(), self.auth())];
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
        let req = self
            .request("PUT", path)
            .header("Content-Type", "application/octet-stream")
            .header("Content-Length", body.len().to_string())
            .body(body);
        let resp = self.client.send(&req)?;
        if !(200..300).contains(&resp.status) {
            return Err(Error::http(resp.status, req.url));
        }
        self.stat(path)
    }

    fn delete(&self, path: &str) -> Result<()> {
        self.guard_write()?;
        let req = self.request("DELETE", path);
        let resp = self.client.send(&req)?;
        if (200..300).contains(&resp.status) || resp.status == 404 {
            Ok(())
        } else {
            Err(Error::http(resp.status, req.url))
        }
    }

    fn rename(&self, from: &str, to: &str) -> Result<()> {
        self.guard_write()?;
        let req = self
            .request("MOVE", from)
            .header("Destination", self.url_for(to))
            .header("Overwrite", "T");
        let resp = self.client.send(&req)?;
        if (200..300).contains(&resp.status) {
            Ok(())
        } else {
            Err(Error::http(resp.status, req.url))
        }
    }

    fn copy(&self, from: &str, to: &str) -> Result<Entry> {
        self.guard_write()?;
        let req = self
            .request("COPY", from)
            .header("Destination", self.url_for(to))
            .header("Overwrite", "T");
        let resp = self.client.send(&req)?;
        if !(200..300).contains(&resp.status) {
            return Err(Error::http(resp.status, req.url));
        }
        self.stat(to)
    }

    fn space(&self) -> Result<Option<Space>> {
        // WebDAV has no standard quota call; the RFC 4331 properties are
        // optional and often absent. Ask for them and report what we get.
        let body = br#"<?xml version="1.0"?>
<d:propfind xmlns:d="DAV:"><d:prop>
  <d:quota-available-bytes/><d:quota-used-bytes/>
</d:prop></d:propfind>"#;
        let mut req = self
            .request("PROPFIND", "")
            .header("Depth", "0")
            .header("Content-Type", "application/xml; charset=utf-8")
            .body(body.to_vec());
        if !req.url.ends_with('/') {
            req.url.push('/');
        }
        let Ok(resp) = self.client.send(&req) else {
            return Ok(None);
        };
        if !(200..300).contains(&resp.status) {
            return Ok(None);
        }
        let text = resp.text();
        let avail = first_number_after(&text, "quota-available-bytes");
        let used = first_number_after(&text, "quota-used-bytes");
        match (avail, used) {
            (Some(a), Some(u)) => Ok(Some(Space::new(a + u, a))),
            (Some(a), None) => Ok(Some(Space {
                total: 0,
                free: a,
                used: 0,
            })),
            _ => Ok(None),
        }
    }

    fn label(&self) -> String {
        self.id.clone()
    }
}

/// Turn a parsed DAV response into the workspace's `Entry`, stripping the
/// configured base folder so paths are relative to this backend.
pub fn entry_from_dav(item: DavItem, base: &str) -> Entry {
    let href = item.href.trim_end_matches('/');
    let decoded = percent_decode(href).unwrap_or_else(|_| href.to_string());
    let trimmed = decoded.trim_start_matches('/');
    let rel = if base.is_empty() {
        trimmed.to_string()
    } else {
        trimmed
            .strip_prefix(base)
            .map(|s| s.trim_start_matches('/').to_string())
            .unwrap_or_else(|| trimmed.to_string())
    };
    Entry {
        path: rel,
        name: item.name.trim_end_matches('/').to_string(),
        is_dir: item.is_dir,
        size: item.size,
        modified: item.modified,
        id: None,
        hash: None,
        mime: item.content_type,
    }
}

/// One parsed `<response>` from a PROPFIND.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct DavItem {
    pub href: String,
    pub name: String,
    pub size: u64,
    pub modified: u64,
    pub is_dir: bool,
    pub content_type: Option<String>,
}

/// Parse a WebDAV `multistatus` body into entries.
///
/// Deliberately a small pull parser: it walks tags, tracks which element it is
/// inside, and ignores namespaces it does not care about.
pub fn parse_multistatus(xml: &str) -> Result<Vec<DavItem>> {
    let mut out: Vec<DavItem> = Vec::new();
    let mut cur: Option<DavItem> = None;
    let mut stack: Vec<String> = Vec::new();
    let bytes: Vec<char> = xml.chars().collect();
    let mut i = 0usize;

    while i < bytes.len() {
        if bytes[i] != '<' {
            i += 1;
            continue;
        }
        // Comment / CDATA / doctype
        if xml[i..].starts_with("<!--") {
            match xml[i..].find("-->") {
                Some(k) => {
                    i += k + 3;
                    continue;
                }
                None => break,
            }
        }
        if xml[i..].starts_with("<![CDATA[") {
            match xml[i..].find("]]>") {
                Some(k) => {
                    i += k + 3;
                    continue;
                }
                None => break,
            }
        }
        if xml[i..].starts_with("<?") {
            match xml[i..].find("?>") {
                Some(k) => {
                    i += k + 2;
                    continue;
                }
                None => break,
            }
        }

        let closing = xml[i..].starts_with("</");
        let self_closing = {
            // find the end of this tag to check for `/>`
            match xml[i..].find('>') {
                Some(k) => xml[i..i + k].trim_end().ends_with('/'),
                None => break,
            }
        };
        let tag_end = match xml[i..].find('>') {
            Some(k) => i + k,
            None => break,
        };
        let inner = &xml[i + if closing { 2 } else { 1 }..tag_end];
        let raw_name = inner
            .trim_end_matches('/')
            .split_whitespace()
            .next()
            .unwrap_or("");
        let name = local_name(raw_name).to_string();

        if closing {
            if stack.last().map(|s| s == &name).unwrap_or(false) {
                stack.pop();
            } else if let Some(pos) = stack.iter().rposition(|s| s == &name) {
                stack.truncate(pos);
            }
            if name == "response" {
                if let Some(item) = cur.take() {
                    out.push(item);
                }
            }
            i = tag_end + 1;
            continue;
        }

        if name == "response" {
            cur = Some(DavItem::default());
        }
        // `<collection/>` is self-closing and carries no text, but it is what
        // marks a directory.
        if name == "collection" {
            if let Some(item) = cur.as_mut() {
                item.is_dir = true;
            }
        }
        if !self_closing {
            stack.push(name.clone());
        }

        // Elements with text content we care about.
        if !self_closing {
            if let Some(close_rel) = xml[tag_end + 1..].find("</") {
                let text_start = tag_end + 1;
                let text_end = text_start + close_rel;
                let text = &xml[text_start..text_end];
                if let Some(item) = cur.as_mut() {
                    apply_element(item, &name, text);
                }
            }
        }
        i = tag_end + 1;
    }

    // A server may omit `displayname`; derive it from the href.
    for item in &mut out {
        if item.name.is_empty() {
            item.name = item
                .href
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or("")
                .to_string();
            if let Ok(decoded) = percent_decode(&item.name) {
                item.name = decoded;
            }
        }
    }
    Ok(out)
}

fn local_name(tag: &str) -> &str {
    match tag.split_once(':') {
        Some((_, local)) => local,
        None => tag,
    }
}

fn apply_element(item: &mut DavItem, name: &str, text: &str) {
    let t = text.trim();
    match name {
        "href" => item.href = t.to_string(),
        "displayname" => item.name = t.to_string(),
        "getcontentlength" => {
            if let Ok(v) = t.parse::<u64>() {
                item.size = v;
            }
        }
        "getlastmodified" => {
            if let Some(ts) = omni_core::hash::parse_http_date(t) {
                item.modified = ts;
            }
        }
        "getcontenttype" => item.content_type = Some(t.to_string()),
        "collection" => item.is_dir = true,
        _ => {}
    }
}

/// The first integer that appears after `<...name>` in the document.
fn first_number_after(xml: &str, name: &str) -> Option<u64> {
    let idx = xml.find(name)?;
    let rest = &xml[idx..];
    let open_end = rest.find('>')?;
    let after = &rest[open_end + 1..];
    let digits: String = after
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(|c| c.is_ascii_digit())
        .collect();
    digits.parse().ok()
}

fn percent_decode(s: &str) -> Result<String> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hi = (b[i + 1] as char).to_digit(16);
            let lo = (b[i + 2] as char).to_digit(16);
            match (hi, lo) {
                (Some(h), Some(l)) => {
                    out.push((h * 16 + l) as u8);
                    i += 3;
                    continue;
                }
                _ => {}
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).map_err(|e| Error::Invalid(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"<?xml version="1.0" encoding="utf-8"?>
<d:multistatus xmlns:d="DAV:">
  <d:response>
    <d:href>/remote.php/dav/files/me/</d:href>
    <d:propstat>
      <d:prop>
        <d:resourcetype><d:collection/></d:resourcetype>
        <d:getlastmodified>Wed, 21 Oct 2015 07:28:00 GMT</d:getlastmodified>
      </d:prop>
    </d:propstat>
  </d:response>
  <d:response>
    <d:href>/remote.php/dav/files/me/report%20final.pdf</d:href>
    <d:propstat>
      <d:prop>
        <d:displayname>report final.pdf</d:displayname>
        <d:resourcetype/>
        <d:getcontentlength>1024</d:getcontentlength>
        <d:getlastmodified>Thu, 22 Oct 2015 07:28:00 GMT</d:getlastmodified>
        <d:getcontenttype>application/pdf</d:getcontenttype>
      </d:prop>
    </d:propstat>
  </d:response>
  <d:response>
    <d:href>/remote.php/dav/files/me/Photos</d:href>
    <d:propstat><d:prop><d:resourcetype><d:collection/></d:resourcetype></d:prop></d:propstat>
  </d:response>
</d:multistatus>"#;

    #[test]
    fn parses_a_real_multistatus() {
        let items = parse_multistatus(SAMPLE).unwrap();
        assert_eq!(items.len(), 3);
        assert!(items[0].is_dir);
        assert_eq!(items[1].name, "report final.pdf");
        assert_eq!(items[1].size, 1024);
        assert_eq!(items[1].modified, omni_core::hash::parse_http_date("Thu, 22 Oct 2015 07:28:00 GMT").unwrap());
        assert_eq!(items[1].content_type.as_deref(), Some("application/pdf"));
        assert!(items[2].is_dir);
        assert_eq!(items[2].name, "Photos");
    }

    #[test]
    fn displayname_is_derived_from_href_when_absent() {
        let xml = r#"<multistatus xmlns="DAV:"><response><href>/a/b%20c.txt</href><propstat><prop><resourcetype/></prop></propstat></response></multistatus>"#;
        let items = parse_multistatus(xml).unwrap();
        assert_eq!(items[0].name, "b c.txt");
    }

    #[test]
    fn self_closing_collection_marks_a_directory() {
        let xml = r#"<multistatus><response><href>/x</href><resourcetype><collection /></resourcetype></response></multistatus>"#;
        let items = parse_multistatus(xml).unwrap();
        assert!(items[0].is_dir, "{:?}", items);
    }

    #[test]
    fn handles_a_d_d_prefix_and_namespace_free_xml() {
        let xml = r#"<D:multistatus xmlns:D="DAV:"><D:response><D:href>/y</D:href><D:getcontentlength>7</D:getcontentlength></D:response></D:multistatus>"#;
        let items = parse_multistatus(xml).unwrap();
        assert_eq!(items[0].size, 7);
    }

    #[test]
    fn quota_numbers_are_extracted() {
        let xml = r#"<prop><quota-available-bytes>5000</quota-available-bytes><quota-used-bytes>1000</quota-used-bytes></prop>"#;
        assert_eq!(first_number_after(xml, "quota-available-bytes"), Some(5000));
        assert_eq!(first_number_after(xml, "quota-used-bytes"), Some(1000));
        assert_eq!(first_number_after(xml, "missing"), None);
    }

    #[test]
    fn percent_decoding() {
        assert_eq!(percent_decode("a%20b").unwrap(), "a b");
        assert_eq!(percent_decode("plain").unwrap(), "plain");
        assert_eq!(percent_decode("%C3%BC").unwrap(), "ü");
        // A lone % is passed through rather than erroring.
        assert_eq!(percent_decode("100%").unwrap(), "100%");
    }

    #[test]
    fn url_for_applies_the_base_folder() {
        let v = WebDav {
            id: "w".into(),
            url: "https://h/dav".into(),
            user: "u".into(),
            pass: "p".into(),
            base: "sub".into(),
            read_only: false,
            client: Client::default(),
        };
        assert_eq!(v.url_for(""), "https://h/dav/sub");
        assert_eq!(v.url_for("a b.txt"), "https://h/dav/sub/a%20b.txt");
    }

    #[test]
    fn factory_requires_a_url_and_credentials() {
        let f = WebDavFactory;
        let cfg = omni_vfs::ProviderConfig::new("x", "X", BackendKind::WebDav);
        let b = Build {
            config: cfg.clone(),
            creds: Default::default(),
            cache_dir: std::env::temp_dir(),
        };
        assert!(f.build(&b).is_err());
        let mut cfg = cfg;
        cfg.options.insert("url".into(), "https://h/dav".into());
        let b = Build {
            config: cfg.clone(),
            creds: Default::default(),
            cache_dir: std::env::temp_dir(),
        };
        assert!(matches!(f.build(&b), Err(Error::Auth(_))));
        let b = Build {
            config: cfg,
            creds: omni_vfs::Credentials::bare_password("u", "p"),
            cache_dir: std::env::temp_dir(),
        };
        assert!(f.build(&b).is_ok());
    }
}

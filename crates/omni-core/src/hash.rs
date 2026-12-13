//! Content and path hashing without external crates beyond `sha2`.

use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::Path;

/// Streaming SHA-256 of a reader, with a cancellation hook every chunk.
pub fn sha256_reader(
    r: &mut impl Read,
    mut on_chunk: impl FnMut(u64) -> crate::error::Result<()>,
) -> crate::error::Result<[u8; 32]> {
    let mut h = Sha256::new();
    let mut buf = vec![0u8; 1 << 20];
    let mut total = 0u64;
    loop {
        let n = r.read(&mut buf)?;
        if n == 0 {
            break;
        }
        h.update(&buf[..n]);
        total += n as u64;
        on_chunk(total)?;
    }
    Ok(h.finalize().into())
}

pub fn sha256_bytes(b: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b);
    h.finalize().into()
}

pub fn sha256_hex(b: &[u8]) -> String {
    hex(&sha256_bytes(b))
}

/// SHA-256 of a file's contents.
pub fn sha256_file(path: &Path) -> crate::error::Result<[u8; 32]> {
    let mut f = std::fs::File::open(path)?;
    sha256_reader(&mut f, |_| Ok(()))
}

/// Lowercase hex, no allocation per byte.
pub fn hex(b: &[u8]) -> String {
    const D: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(b.len() * 2);
    for &x in b {
        s.push(D[(x >> 4) as usize] as char);
        s.push(D[(x & 0xf) as usize] as char);
    }
    s
}

pub fn unhex(s: &str) -> Option<Vec<u8>> {
    if s.len() % 2 != 0 {
        return None;
    }
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(s.len() / 2);
    for pair in b.chunks_exact(2) {
        let hi = (pair[0] as char).to_digit(16)?;
        let lo = (pair[1] as char).to_digit(16)?;
        out.push((hi * 16 + lo) as u8);
    }
    Some(out)
}

/// Normalise a remote path: forward slashes, no leading/trailing slash, no `.`
/// segments. `..` is rejected — it would escape the root.
pub fn normalize_path(p: &str) -> crate::error::Result<String> {
    let mut parts: Vec<&str> = Vec::new();
    let slashed = p.replace('\\', "/");
    for seg in slashed.split('/') {
        match seg {
            "" | "." => continue,
            ".." => return Err(crate::error::Error::Path(format!("'{p}' escapes the root"))),
            s => parts.push(s),
        }
    }
    Ok(parts.join("/"))
}

/// Percent-encode one path segment (spaces, unicode, reserved characters)
/// while leaving `/` alone when `keep_slash`.
pub fn encode_path(p: &str, keep_slash: bool) -> String {
    let mut out = String::with_capacity(p.len());
    for b in p.bytes() {
        let safe = b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~')
            || (keep_slash && b == b'/');
        if safe {
            out.push(b as char);
        } else {
            out.push('%');
            out.push_str(&format!("{b:02X}"));
        }
    }
    out
}

pub fn parse_last_modified(secs: u64) -> String {
    // RFC 1123 for HTTP: "Sun, 06 Nov 1994 08:49:37 GMT"
    let days = secs / 86_400;
    let rem = secs % 86_400;
    let (y, m, d) = civil_from_days(days as i64);
    let wd = ((days + 4) % 7) as usize; // 1970-01-01 was a Thursday
    const WD: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MO: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    format!(
        "{}, {:02} {} {:04} {:02}:{:02}:{:02} GMT",
        WD[wd],
        d,
        MO[(m - 1) as usize],
        y,
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// Howard Hinnant's civil-from-days.
pub fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (if m <= 2 { y + 1 } else { y }, m, d)
}

/// Parse an HTTP `Last-Modified` / RFC 3339 timestamp into unix seconds.
pub fn parse_http_date(s: &str) -> Option<u64> {
    // Only what real providers send: "Sun, 06 Nov 1994 08:49:37 GMT" and the
    // ISO forms seen in JSON listings.
    if let Some(t) = s.strip_suffix('Z') {
        if t.len() >= 19 && t.as_bytes()[10] == b'T' {
            let (date, time) = t.split_at(10);
            let (y, mo, d) = parse_ymd(date)?;
            let hm = parse_hms(&time[1..])?;
            return Some(days_from_civil(y, mo, d) as u64 * 86_400 + hm);
        }
    }
    let mut it = s.split_whitespace();
    let _wd = it.next()?;
    let d = it.next()?.parse::<i64>().ok()?;
    let mon = it.next()?;
    let mo = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"]
        .iter()
        .position(|m| *m == mon)? as i64
        + 1;
    let y = it.next()?.parse::<i64>().ok()?;
    let hm = parse_hms(it.next()?)?;
    Some(days_from_civil(y, mo, d) as u64 * 86_400 + hm)
}

fn parse_ymd(d: &str) -> Option<(i64, i64, i64)> {
    let mut p = d.split('-');
    Some((
        p.next()?.parse().ok()?,
        p.next()?.parse().ok()?,
        p.next()?.parse().ok()?,
    ))
}

fn parse_hms(t: &str) -> Option<u64> {
    let mut p = t.split(':');
    let h: u64 = p.next()?.parse().ok()?;
    let m: u64 = p.next()?.parse().ok()?;
    let s: u64 = p.next().unwrap_or("0").split('.').next()?.parse().ok()?;
    Some(h * 3600 + m * 60 + s)
}

pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sha256_known_vectors() {
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
    }

    #[test]
    fn hex_roundtrip() {
        let b = [0x00u8, 0x0f, 0xa5, 0xff];
        assert_eq!(hex(&b), "000fa5ff");
        assert_eq!(unhex("000fa5ff").unwrap(), b);
        assert!(unhex("abc").is_none());
    }

    #[test]
    fn path_normalisation() {
        assert_eq!(normalize_path("/a//b/./c/").unwrap(), "a/b/c");
        assert_eq!(normalize_path("a\\b").unwrap(), "a/b");
        assert!(normalize_path("a/../../etc/passwd").is_err());
        assert_eq!(normalize_path("").unwrap(), "");
    }

    #[test]
    fn encoding_keeps_slash_when_asked() {
        assert_eq!(encode_path("a b/c.txt", true), "a%20b/c.txt");
        assert_eq!(encode_path("a b/c.txt", false), "a%20b%2Fc.txt");
        assert_eq!(encode_path("ü", true), "%C3%BC");
    }

    #[test]
    fn http_date_roundtrip() {
        let s = parse_http_date("Sun, 06 Nov 1994 08:49:37 GMT").unwrap();
        assert_eq!(days_from_civil(1994, 11, 6), (s / 86_400) as i64);
        assert_eq!(s % 86_400, 8 * 3600 + 49 * 60 + 37);
        assert_eq!(parse_last_modified(s), "Sun, 06 Nov 1994 08:49:37 GMT");
        assert_eq!(
            parse_http_date("2024-05-31T16:15:57Z"),
            Some(days_from_civil(2024, 5, 31) as u64 * 86400 + 16 * 3600 + 15 * 60 + 57)
        );
        assert!(parse_http_date("nonsense").is_none());
    }

    #[test]
    fn civil_days_are_inverse() {
        for (y, m, d) in [(1970, 1, 1), (2000, 2, 29), (2026, 12, 13)] {
            let z = days_from_civil(y, m, d);
            assert_eq!(civil_from_days(z), (y, m, d));
        }
    }
}

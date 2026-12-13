//! Formatting helpers shared by the GUI and the CLI so a size looks the same
//! everywhere.

use crate::settings::SizeUnit;

/// Human byte size: "1.5 GB" (decimal) or "1.4 GiB" (binary).
pub fn bytes_with(size: u64, unit: SizeUnit) -> String {
    let (base, names) = match unit {
        SizeUnit::Binary => (
            1024.0,
            ["B", "KiB", "MiB", "GiB", "TiB", "PiB", "EiB"],
        ),
        SizeUnit::Decimal => (
            1000.0,
            ["B", "KB", "MB", "GB", "TB", "PB", "EB"],
        ),
    };
    if size < base as u64 {
        return format!("{size} B");
    }
    let mut v = size as f64;
    let mut i = 0usize;
    while v >= base && i + 1 < names.len() {
        v /= base;
        i += 1;
    }
    if v >= 100.0 {
        format!("{v:.0} {}", names[i])
    } else if v >= 10.0 {
        format!("{v:.1} {}", names[i])
    } else {
        format!("{v:.2} {}", names[i])
    }
}

pub fn bytes(size: u64) -> String {
    bytes_with(size, SizeUnit::Binary)
}

/// "3.2 MB/s" from a bytes-per-second number.
pub fn rate(bps: u64) -> String {
    if bps == 0 {
        return "—".into();
    }
    format!("{}/s", bytes(bps))
}

/// Seconds as "1h 04m", "4m 12s", "9s".
pub fn duration(secs: u64) -> String {
    if secs < 60 {
        return format!("{secs}s");
    }
    let h = secs / 3600;
    let m = (secs % 3600) / 60;
    let s = secs % 60;
    if h > 0 {
        format!("{h}h {m:02}m")
    } else {
        format!("{m}m {s:02}s")
    }
}

/// Compact count: 1234 -> "1.2k".
pub fn count(n: u64) -> String {
    if n < 1000 {
        return n.to_string();
    }
    if n < 1_000_000 {
        return format!("{:.1}k", n as f64 / 1000.0);
    }
    format!("{:.1}M", n as f64 / 1_000_000.0)
}

/// Truncate the middle of a long path so both ends stay visible.
pub fn middle_truncate(s: &str, max: usize) -> String {
    let n = s.chars().count();
    if n <= max || max < 8 {
        return s.to_string();
    }
    let keep = max - 3;
    let head = keep / 2;
    let tail = keep - head;
    let head_s: String = s.chars().take(head).collect();
    let tail_s: String = s.chars().skip(n - tail).collect();
    format!("{head_s}…{tail_s}")
}

/// "yesterday 14:02" style relative timestamp from unix seconds.
pub fn when(unix: u64, now: u64) -> String {
    if unix == 0 {
        return "—".into();
    }
    if now.saturating_sub(unix) < 60 {
        return "just now".into();
    }
    let d = now.saturating_sub(unix);
    if d < 3600 {
        return format!("{}m ago", d / 60);
    }
    if d < 86_400 {
        return format!("{}h ago", d / 3600);
    }
    let days = d / 86_400;
    if days == 1 {
        return "yesterday".into();
    }
    if days < 30 {
        return format!("{days}d ago");
    }
    let (y, m, day) = crate::hash::civil_from_days((unix / 86_400) as i64);
    format!("{y}-{m:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn size_formats() {
        assert_eq!(bytes(0), "0 B");
        assert_eq!(bytes(999), "999 B");
        assert_eq!(bytes(1024), "1.00 KiB");
        assert_eq!(bytes(1536), "1.50 KiB");
        assert_eq!(bytes(1024 * 1024), "1.00 MiB");
        assert_eq!(bytes_with(1_000_000, SizeUnit::Decimal), "1.00 MB");
        assert_eq!(bytes(150 * 1024 * 1024 * 1024), "150 GiB");
    }

    #[test]
    fn duration_formats() {
        assert_eq!(duration(9), "9s");
        assert_eq!(duration(252), "4m 12s");
        assert_eq!(duration(3840), "1h 04m");
    }

    #[test]
    fn truncation_keeps_both_ends() {
        let s = middle_truncate("/home/user/many/nested/folders/file.txt", 20);
        assert!(s.starts_with("/home"));
        assert!(s.ends_with("file.txt"));
        assert!(s.chars().count() <= 20);
    }

    #[test]
    fn relative_when() {
        let now = 1_700_000_000;
        assert_eq!(when(now - 5, now), "just now");
        assert_eq!(when(now - 120, now), "2m ago");
        assert_eq!(when(now - 7200, now), "2h ago");
        assert_eq!(when(now - 86_400, now), "yesterday");
        assert_eq!(when(0, now), "—");
    }

    #[test]
    fn counts() {
        assert_eq!(count(999), "999");
        assert_eq!(count(1200), "1.2k");
        assert_eq!(count(2_500_000), "2.5M");
    }
}

//! Glob matching for file placement rules and include/exclude filters.
//! Supports `*`, `?` and `[...]` in a single path segment, plus `**` for any
//! number of segments — the subset every backup tool's users expect.

/// Match a whole path against a pattern with `**` crossing `/`.
pub fn match_path(pattern: &str, path: &str) -> bool {
    let p: Vec<&str> = pattern.split('/').filter(|s| !s.is_empty()).collect();
    let s: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    match_segments(&p, &s)
}

fn match_segments(pat: &[&str], seg: &[&str]) -> bool {
    if pat.is_empty() {
        return seg.is_empty();
    }
    if pat[0] == "**" {
        // `**` consumes zero or more segments.
        for skip in 0..=seg.len() {
            if match_segments(&pat[1..], &seg[skip..]) {
                return true;
            }
        }
        return false;
    }
    if seg.is_empty() {
        return false;
    }
    match_segment(pat[0], seg[0]) && match_segments(&pat[1..], &seg[1..])
}

/// Match one path segment against a wildcard pattern (`*`, `?`, `[abc]`).
pub fn match_segment(pat: &str, name: &str) -> bool {
    let p: Vec<char> = pat.chars().collect();
    let n: Vec<char> = name.chars().collect();
    seg(&p, 0, &n, 0)
}

fn seg(p: &[char], mut pi: usize, n: &[char], mut ni: usize) -> bool {
    while pi < p.len() {
        match p[pi] {
            '*' => {
                // Collapse consecutive stars.
                while pi + 1 < p.len() && p[pi + 1] == '*' {
                    pi += 1;
                }
                if pi + 1 == p.len() {
                    return true;
                }
                for skip in ni..=n.len() {
                    if seg(p, pi + 1, n, skip) {
                        return true;
                    }
                }
                return false;
            }
            '?' => {
                if ni >= n.len() {
                    return false;
                }
                pi += 1;
                ni += 1;
            }
            '[' => {
                if ni >= n.len() {
                    return false;
                }
                let (matched, next) = match_class(p, pi, n[ni]);
                match next {
                    Some(np) => {
                        if !matched {
                            return false;
                        }
                        pi = np;
                        ni += 1;
                    }
                    None => {
                        // Unterminated class: treat `[` literally.
                        if n[ni] != '[' {
                            return false;
                        }
                        pi += 1;
                        ni += 1;
                    }
                }
            }
            c => {
                if ni >= n.len() || n[ni] != c {
                    return false;
                }
                pi += 1;
                ni += 1;
            }
        }
    }
    ni == n.len()
}

/// Returns (matched, index after the closing `]`) or (_, None) if unterminated.
fn match_class(p: &[char], start: usize, c: char) -> (bool, Option<usize>) {
    let mut i = start + 1;
    let negate = i < p.len() && (p[i] == '!' || p[i] == '^');
    if negate {
        i += 1;
    }
    let mut hit = false;
    let mut first = true;
    while i < p.len() {
        if p[i] == ']' && !first {
            return (hit != negate, Some(i + 1));
        }
        first = false;
        // Range a-b
        if i + 2 < p.len() && p[i + 1] == '-' && p[i + 2] != ']' {
            if c >= p[i] && c <= p[i + 2] {
                hit = true;
            }
            i += 3;
        } else {
            if p[i] == c {
                hit = true;
            }
            i += 1;
        }
    }
    (false, None)
}

/// Does any pattern in the list match? An empty list matches nothing.
pub fn match_any(patterns: &[String], path: &str) -> bool {
    patterns
        .iter()
        .any(|p| match_path(p, path) || match_segment(p, path.rsplit('/').next().unwrap_or(path)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basics() {
        assert!(match_segment("*.mkv", "movie.mkv"));
        assert!(!match_segment("*.mkv", "movie.mp4"));
        assert!(match_segment("*", "anything"));
        assert!(match_segment("a?c", "abc"));
        assert!(!match_segment("a?c", "ac"));
    }

    #[test]
    fn classes() {
        assert!(match_segment("[abc].txt", "b.txt"));
        assert!(!match_segment("[abc].txt", "z.txt"));
        assert!(match_segment("[a-z]*.log", "march.log"));
        assert!(match_segment("[!0-9]*", "abc"));
        assert!(!match_segment("[!0-9]*", "1abc"));
    }

    #[test]
    fn double_star_crosses_directories() {
        assert!(match_path("Movies/**/*.mkv", "Movies/2019/a/b.mkv"));
        assert!(match_path("**/*.tmp", "a/b/c.tmp"));
        assert!(!match_path("Movies/**/*.mkv", "Music/a.mkv"));
        assert!(match_path("**", "any/path/at/all"));
    }

    #[test]
    fn patterns_list() {
        let pats = vec!["*.iso".to_string(), "backup/**".to_string()];
        assert!(match_any(&pats, "x/y/disk.iso"));
        assert!(match_any(&pats, "backup/2024/a.bin"));
        assert!(!match_any(&pats, "photos/a.jpg"));
        assert!(!match_any(&[], "anything"));
    }
}

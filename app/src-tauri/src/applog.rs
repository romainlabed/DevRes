//! Plain-text log file (`devres.log` in the data folder) so failures can be diagnosed after the fact.

use std::io::Write;
use std::path::PathBuf;
use std::sync::OnceLock;

static FILE: OnceLock<PathBuf> = OnceLock::new();
const MAX: u64 = 1 << 20; // shortcut: one backup file (devres.log.1), upgrade if 2 MB of history is not enough

pub fn init(dir: &std::path::Path) {
    let _ = FILE.set(dir.join("devres.log"));
}

pub fn path() -> Option<PathBuf> {
    FILE.get().cloned()
}

/// Appends "2026-12-10 14:03:22 [ERROR] source: message" (message on one or more lines, indented).
pub fn write(level: &str, src: &str, msg: &str) {
    let Some(p) = FILE.get() else { return };
    if std::fs::metadata(p).map(|m| m.len() > MAX).unwrap_or(false) {
        let _ = std::fs::rename(p, p.with_extension("log.1"));
    }
    let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) else { return };
    let ts = crate::history::now();
    let (h, m, s) = ((ts % 86400) / 3600, (ts % 3600) / 60, ts % 60);
    let days = ts.div_euclid(86400);
    // civil date from days since 1970 (Howard Hinnant), UTC
    let z = days + 719468;
    let era = z.div_euclid(146097);
    let doe = z - era * 146097;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let mo = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(mo <= 2);
    let body = msg.trim_end().replace('\n', "\n    ");
    let _ = writeln!(f, "{y:04}-{mo:02}-{d:02} {h:02}:{m:02}:{s:02} [{level}] {src}: {body}");
}

/// The last `n` lines, oldest first.
pub fn tail(n: usize) -> String {
    let Some(p) = FILE.get() else { return String::new() };
    let text = std::fs::read_to_string(p).unwrap_or_default();
    // a multi-line entry stays together: entries start with a date
    let mut entries: Vec<&str> = Vec::new();
    let mut start = 0;
    for (i, _) in text.match_indices("\n20") {
        entries.push(&text[start..i]);
        start = i + 1;
    }
    if start < text.len() {
        entries.push(&text[start..]);
    }
    entries[entries.len().saturating_sub(n)..].join("\n")
}

#[cfg(test)]
mod tests {
    #[test]
    fn writes_and_reads_back_entries() {
        let dir = std::env::temp_dir().join(format!("devres-log-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        super::init(&dir);
        super::write("INFO", "a", "one");
        super::write("ERROR", "b", "two\nlines");
        let t = super::tail(1);
        assert!(t.contains("[ERROR] b: two\n    lines"), "{t}");
        assert!(!t.contains("one"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

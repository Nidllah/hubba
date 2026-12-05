//! Small time helpers (no extra dependencies).

use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds since 1970-01-01 UTC.
pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// "just now", "5 min ago", "3 h ago", "2 d ago", "4 w ago".
pub fn relative(ts: i64) -> String {
    let d = (now_unix() - ts).max(0);
    match d {
        0..=59 => "just now".into(),
        60..=3599 => format!("{} min ago", d / 60),
        3600..=86_399 => format!("{} h ago", d / 3600),
        86_400..=1_209_599 => format!("{} d ago", d / 86_400),
        _ => format!("{} w ago", d / 604_800),
    }
}

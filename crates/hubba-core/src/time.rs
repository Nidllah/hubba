//! Small time helpers (std + the OS; no date/time crate).

use std::time::{SystemTime, UNIX_EPOCH};

/// Seconds since 1970-01-01 UTC.
pub fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// Date and time in the computer's time zone: "5 Dec 14:02" (with the year if it isn't
/// this year).
pub fn local_datetime(ts: i64) -> String {
    let (Some(t), Some(now)) = (local_parts(ts), local_parts(now_unix())) else {
        return String::new();
    };
    format_parts(t, t.year == now.year)
}

/// A moment split into calendar fields in the local time zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Parts {
    year: i32,
    /// 1..=12
    month: u32,
    day: u32,
    hour: u32,
    minute: u32,
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

fn format_parts(t: Parts, this_year: bool) -> String {
    let month = MONTHS[(t.month.clamp(1, 12) - 1) as usize];
    if this_year {
        format!("{} {month} {:02}:{:02}", t.day, t.hour, t.minute)
    } else {
        format!("{} {month} {} {:02}:{:02}", t.day, t.year, t.hour, t.minute)
    }
}

/// The OS converts to local time (its own time zone rules, daylight saving included),
/// so hubba needs no time zone database of its own.
#[cfg(unix)]
fn local_parts(ts: i64) -> Option<Parts> {
    let t = libc::time_t::try_from(ts).ok()?;
    // SAFETY: `tm` is plain data (all-zero is valid) and localtime_r only writes into
    // the buffer we pass; it returns null on failure.
    let tm = unsafe {
        let mut tm: libc::tm = std::mem::zeroed();
        if libc::localtime_r(&raw const t, &raw mut tm).is_null() {
            return None;
        }
        tm
    };
    Some(Parts {
        year: tm.tm_year + 1900,
        month: u32::try_from(tm.tm_mon + 1).ok()?,
        day: u32::try_from(tm.tm_mday).ok()?,
        hour: u32::try_from(tm.tm_hour).ok()?,
        minute: u32::try_from(tm.tm_min).ok()?,
    })
}

#[cfg(windows)]
fn local_parts(ts: i64) -> Option<Parts> {
    use windows_sys::Win32::Foundation::{FILETIME, SYSTEMTIME};
    use windows_sys::Win32::System::Time::{
        FileTimeToSystemTime, GetDynamicTimeZoneInformation, SystemTimeToTzSpecificLocalTimeEx,
        DYNAMIC_TIME_ZONE_INFORMATION,
    };
    // FILETIME counts 100 ns steps since 1601-01-01 UTC.
    let ticks = u64::try_from(ts.checked_add(11_644_473_600)?.checked_mul(10_000_000)?).ok()?;
    let ft = FILETIME {
        dwLowDateTime: ticks as u32,
        dwHighDateTime: (ticks >> 32) as u32,
    };
    // SAFETY: all structs are plain data (all-zero is valid) and each call only reads
    // or writes the structs we pass; failures are reported by a zero return.
    let local = unsafe {
        let mut utc: SYSTEMTIME = std::mem::zeroed();
        let mut tz: DYNAMIC_TIME_ZONE_INFORMATION = std::mem::zeroed();
        let mut local: SYSTEMTIME = std::mem::zeroed();
        if FileTimeToSystemTime(&raw const ft, &raw mut utc) == 0 {
            return None;
        }
        GetDynamicTimeZoneInformation(&raw mut tz);
        if SystemTimeToTzSpecificLocalTimeEx(&raw const tz, &raw const utc, &raw mut local) == 0 {
            return None;
        }
        local
    };
    Some(Parts {
        year: i32::from(local.wYear),
        month: u32::from(local.wMonth),
        day: u32::from(local.wDay),
        hour: u32::from(local.wHour),
        minute: u32::from(local.wMinute),
    })
}

#[cfg(not(any(unix, windows)))]
fn local_parts(_ts: i64) -> Option<Parts> {
    None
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_with_and_without_year() {
        let t = Parts {
            year: 2025,
            month: 12,
            day: 5,
            hour: 4,
            minute: 2,
        };
        assert_eq!(format_parts(t, true), "5 Dec 04:02");
        assert_eq!(format_parts(t, false), "5 Dec 2025 04:02");
    }

    #[test]
    #[cfg_attr(miri, ignore)] // calls into the OS
    fn local_time_is_close_to_utc() {
        // 2025-12-05 14:02:00 UTC. Every real time zone is within -12..+14 h of UTC,
        // so the local date is the 4th, 5th or 6th of December 2025.
        let p = local_parts(1_764_943_320).expect("OS converts to local time");
        assert_eq!((p.year, p.month), (2025, 12));
        assert!((4..=6).contains(&p.day), "{p:?}");
        assert_eq!(p.minute % 15, 2, "offsets are whole quarter hours: {p:?}");
        assert!(!local_datetime(1_764_943_320).is_empty());
    }

    #[test]
    #[cfg_attr(miri, ignore)] // calls into the OS
    fn utc_zone_gives_utc_fields() {
        // Only checkable where the zone is known to be UTC (CI runners on Linux/macOS).
        if std::env::var("TZ").as_deref() == Ok("UTC") {
            let p = local_parts(1_764_943_320).unwrap();
            assert_eq!(
                p,
                Parts {
                    year: 2025,
                    month: 12,
                    day: 5,
                    hour: 14,
                    minute: 2
                }
            );
        }
    }
}

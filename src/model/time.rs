use chrono::{DateTime, Local, NaiveDate, NaiveDateTime, TimeZone};

/// Returns the current time as an epoch in seconds; `DEVBOARD_NOW` (RFC 3339) overrides the clock for tests.
pub fn now_ts() -> f64 {
    if let Some(t) = std::env::var("DEVBOARD_NOW").ok().and_then(|v| parse_ts(&v)) {
        return t;
    }
    let n = Local::now();
    n.timestamp() as f64 + f64::from(n.timestamp_subsec_micros()) / 1e6
}

/// Returns the current local time as ISO 8601 with seconds and a numeric offset, e.g. `2026-10-16T12:00:01-03:00`.
pub fn now() -> String {
    iso(now_ts())
}

/// Returns an epoch in seconds as local ISO 8601 time with seconds and a numeric offset (`+00:00` in UTC, never `Z`).
pub fn iso(ts: f64) -> String {
    let secs = ts.floor() as i64;
    match Local.timestamp_opt(secs, 0).single() {
        Some(t) => t.format("%Y-%m-%dT%H:%M:%S%:z").to_string(),
        None => String::new(),
    }
}

/// Parses an ISO 8601 time like Python's `datetime.fromisoformat` (with or without offset, seconds or fraction; a date alone is midnight; a time without offset is local) and returns its epoch in seconds, or None when the text is not a time.
pub fn parse_ts(text: &str) -> Option<f64> {
    let t = text.trim();
    if let Ok(d) = DateTime::parse_from_rfc3339(t) {
        return Some(d.timestamp() as f64 + f64::from(d.timestamp_subsec_micros()) / 1e6);
    }
    for f in ["%Y-%m-%dT%H:%M%:z", "%Y-%m-%d %H:%M:%S%:z", "%Y-%m-%dT%H:%M:%S%.f%:z"] {
        if let Ok(d) = DateTime::parse_from_str(t, f) {
            return Some(d.timestamp() as f64);
        }
    }
    for f in ["%Y-%m-%dT%H:%M:%S%.f", "%Y-%m-%dT%H:%M:%S", "%Y-%m-%dT%H:%M", "%Y-%m-%d %H:%M:%S", "%Y-%m-%d %H:%M"] {
        if let Ok(n) = NaiveDateTime::parse_from_str(t, f) {
            return Local.from_local_datetime(&n).earliest().map(|d| d.timestamp() as f64);
        }
    }
    let d = NaiveDate::parse_from_str(t, "%Y-%m-%d").ok()?;
    Local.from_local_datetime(&d.and_hms_opt(0, 0, 0)?).earliest().map(|d| d.timestamp() as f64)
}

/// Returns how people read a time: `HH:MM` when the ISO text's date is today's local date, else `YYYY-MM-DD HH:MM`; shorter texts are sliced the same way without failing.
pub fn short_time(iso_text: &str) -> String {
    let chars: Vec<char> = iso_text.chars().collect();
    let slice = |a: usize, b: usize| -> String { chars[a.min(chars.len())..b.min(chars.len())].iter().collect() };
    let today = now();
    if slice(0, 10) == today.chars().take(10).collect::<String>() {
        slice(11, 16)
    } else {
        slice(0, 16).replace('T', " ")
    }
}

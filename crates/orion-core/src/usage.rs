//! Claude plan usage, as Claude Code reports it to its status line command
//! (`rate_limits.five_hour` and `rate_limits.seven_day`: percent used and the
//! reset time). Orion's status line hook saves the latest numbers and one
//! value per day, which gives the week's day-by-day bars.
use chrono::{DateTime, Duration, Local, NaiveDate, TimeZone};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    /// 5-hour window: percent used (0-100) and reset (Unix seconds).
    pub session: Option<f32>,
    pub session_reset: Option<i64>,
    /// 7-day window.
    pub week: Option<f32>,
    pub week_reset: Option<i64>,
    /// "Opus", "Sonnet"...
    pub model: String,
    /// When Claude Code last reported (Unix seconds).
    pub at: i64,
}

/// Read the JSON Claude Code passes on stdin to its status line command.
pub fn from_statusline(v: &serde_json::Value, now: i64) -> Usage {
    let f = |a: &str, b: &str| v.get("rate_limits")?.get(a)?.get(b)?.as_f64();
    let model = v
        .get("model")
        .and_then(|m| m.get("display_name"))
        .and_then(|d| d.as_str())
        .unwrap_or("")
        .split_whitespace()
        .next()
        .unwrap_or("")
        .to_string();
    Usage {
        session: f("five_hour", "used_percentage").map(|x| x as f32),
        session_reset: f("five_hour", "resets_at").map(|x| x as i64),
        week: f("seven_day", "used_percentage").map(|x| x as f32),
        week_reset: f("seven_day", "resets_at").map(|x| x as i64),
        model,
        at: now,
    }
}

/// One value per day: the highest weekly percent seen that day.
pub type Days = BTreeMap<NaiveDate, f32>;

pub fn record(days: &mut Days, date: NaiveDate, week: f32) {
    let e = days.entry(date).or_insert(week);
    if week > *e {
        *e = week;
    }
    if let Some(cut) = date.checked_sub_signed(Duration::days(21)) {
        days.retain(|d, _| *d >= cut);
    }
}

/// The 7 days of the current weekly window (it starts 7 days before the
/// reset). Each: how many points of the weekly limit were used that day;
/// None for days still to come.
pub fn week_bars(days: &Days, start: NaiveDate, today: NaiveDate) -> [Option<f32>; 7] {
    let mut out = [None; 7];
    let mut prev = 0.0f32;
    for (i, o) in out.iter_mut().enumerate() {
        let d = start + Duration::days(i as i64);
        if d > today {
            break;
        }
        let v = days.get(&d).copied().unwrap_or(prev).max(prev);
        *o = Some((v - prev).max(0.0));
        prev = v;
    }
    out
}

/// "2h 14m", "45m", "3d 4h".
pub fn left_text(secs: i64) -> String {
    let s = secs.max(0);
    let (d, h, m) = (s / 86400, (s % 86400) / 3600, (s % 3600) / 60);
    if d > 0 {
        format!("{d}d {h}h")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else {
        format!("{m}m")
    }
}

/// Everything the widget shows, worked out from the saved numbers.
#[derive(Debug, Clone, PartialEq)]
pub struct View {
    pub session: f32,
    pub week: f32,
    pub session_left: String,
    /// When the week resets, as a local time.
    pub week_reset: Option<DateTime<Local>>,
    /// Percent of the weekly limit that can still be used each day.
    pub per_day: f32,
    /// Where the week ends at the current pace.
    pub pace_end: f32,
    pub start: NaiveDate,
    pub bars: [Option<f32>; 7],
}

pub fn view(u: &Usage, days: &Days, now: i64) -> View {
    let week = u.week.unwrap_or(0.0);
    let session = u.session.unwrap_or(0.0);
    let session_left = u.session_reset.map(|r| left_text(r - now)).unwrap_or_default();
    let reset = u.week_reset.and_then(|r| Local.timestamp_opt(r, 0).single());
    let today = Local.timestamp_opt(now, 0).single().map(|t| t.date_naive()).unwrap_or_default();
    let start_ts = u.week_reset.map(|r| r - 7 * 86400).unwrap_or(now);
    let start = Local.timestamp_opt(start_ts, 0).single().map(|t| t.date_naive()).unwrap_or(today);
    let days_left = u.week_reset.map(|r| (r - now) as f32 / 86400.0).unwrap_or(0.0);
    let per_day = if days_left > 0.05 { (100.0 - week).max(0.0) / days_left } else { 0.0 };
    let elapsed = ((now - start_ts) as f32 / (7.0 * 86400.0)).clamp(0.02, 1.0);
    let pace_end = (week / elapsed).min(999.0);
    View { session, week, session_left, week_reset: reset, per_day, pace_end, start, bars: week_bars(days, start, today) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_statusline() {
        let v: serde_json::Value = serde_json::from_str(
            r#"{"model":{"display_name":"Opus 5.5"},"rate_limits":{"five_hour":{"used_percentage":23.5,"resets_at":1738425600},"seven_day":{"used_percentage":41.2,"resets_at":1738857600}}}"#,
        )
        .unwrap();
        let u = from_statusline(&v, 5);
        assert_eq!(u.session, Some(23.5));
        assert_eq!(u.week_reset, Some(1738857600));
        assert_eq!(u.model, "Opus");
        let none = from_statusline(&serde_json::json!({}), 5);
        assert_eq!(none.week, None);
    }

    #[test]
    fn bars_are_daily_differences() {
        let d0 = NaiveDate::from_ymd_opt(2026, 12, 7).unwrap();
        let mut days = Days::new();
        record(&mut days, d0, 10.0);
        record(&mut days, d0, 12.0);
        record(&mut days, d0 + Duration::days(2), 30.0);
        let b = week_bars(&days, d0, d0 + Duration::days(3));
        assert_eq!(b[0], Some(12.0));
        assert_eq!(b[1], Some(0.0));
        assert_eq!(b[2], Some(18.0));
        assert_eq!(b[3], Some(0.0));
        assert_eq!(b[4], None);
    }

    #[test]
    fn left() {
        assert_eq!(left_text(2 * 3600 + 14 * 60), "2h 14m");
        assert_eq!(left_text(45 * 60), "45m");
        assert_eq!(left_text(3 * 86400 + 4 * 3600), "3d 4h");
    }
}

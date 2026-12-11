//! A small iCalendar (.ics) reader for the calendar section: events with a
//! start, an end, a title and simple repeats (RRULE daily/weekly/monthly/
//! yearly with INTERVAL, COUNT, UNTIL, BYDAY for weekly; EXDATE).
//!
//! Times: `...Z` is UTC and converted to local time; a TZID or a floating time
//! is taken as local time (right for calendars in your own time zone, which
//! is the usual case).
use chrono::{DateTime, Datelike, Duration, Local, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Utc, Weekday};

#[derive(Debug, Clone, PartialEq)]
pub struct Event {
    pub summary: String,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub all_day: bool,
    rule: Option<Rule>,
    exdates: Vec<NaiveDateTime>,
    uid: String,
    recurrence_id: Option<NaiveDateTime>,
}

#[derive(Debug, Clone, PartialEq)]
struct Rule {
    freq: Freq,
    interval: u32,
    count: Option<u32>,
    until: Option<NaiveDateTime>,
    by_day: Vec<Weekday>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

/// One occurrence, in local time.
#[derive(Debug, Clone, PartialEq)]
pub struct Occurrence {
    pub uid: String,
    pub summary: String,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub all_day: bool,
}

impl Event {
    /// A one-off event (typed in by hand).
    pub fn single(uid: &str, summary: &str, start: NaiveDateTime, end: NaiveDateTime, all_day: bool) -> Self {
        Event { summary: summary.into(), start, end, all_day, rule: None, exdates: Vec::new(), uid: uid.into(), recurrence_id: None }
    }
}

/// Lines with folded continuations joined.
fn unfold(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for raw in text.split('\n') {
        let line = raw.trim_end_matches('\r');
        if (line.starts_with(' ') || line.starts_with('\t')) && !out.is_empty() {
            out.last_mut().unwrap().push_str(&line[1..]);
        } else {
            out.push(line.to_string());
        }
    }
    out
}

fn unescape(s: &str) -> String {
    let mut out = String::new();
    let mut it = s.chars();
    while let Some(c) = it.next() {
        if c == '\\' {
            match it.next() {
                Some('n') | Some('N') => out.push(' '),
                Some(o) => out.push(o),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Parse a date or date-time value. Returns (local time, all-day).
fn parse_time(params: &str, value: &str) -> Option<(NaiveDateTime, bool)> {
    let v = value.trim();
    if params.contains("VALUE=DATE") && !params.contains("VALUE=DATE-TIME") || v.len() == 8 {
        let d = NaiveDate::parse_from_str(v, "%Y%m%d").ok()?;
        return Some((d.and_time(NaiveTime::MIN), true));
    }
    if let Some(u) = v.strip_suffix('Z') {
        let t = NaiveDateTime::parse_from_str(u, "%Y%m%dT%H%M%S").ok()?;
        let local: DateTime<Local> = Utc.from_utc_datetime(&t).with_timezone(&Local);
        return Some((local.naive_local(), false));
    }
    NaiveDateTime::parse_from_str(v, "%Y%m%dT%H%M%S").ok().map(|t| (t, false))
}

fn weekday(s: &str) -> Option<Weekday> {
    // "MO", "TU"... possibly with an ordinal ("1MO"), which is ignored
    let s = s.trim_start_matches(|c: char| c == '+' || c == '-' || c.is_ascii_digit());
    Some(match s {
        "MO" => Weekday::Mon,
        "TU" => Weekday::Tue,
        "WE" => Weekday::Wed,
        "TH" => Weekday::Thu,
        "FR" => Weekday::Fri,
        "SA" => Weekday::Sat,
        "SU" => Weekday::Sun,
        _ => return None,
    })
}

fn parse_rule(v: &str) -> Option<Rule> {
    let mut r = Rule { freq: Freq::Daily, interval: 1, count: None, until: None, by_day: Vec::new() };
    let mut freq = None;
    for part in v.split(';') {
        let (k, val) = part.split_once('=')?;
        match k {
            "FREQ" => {
                freq = Some(match val {
                    "DAILY" => Freq::Daily,
                    "WEEKLY" => Freq::Weekly,
                    "MONTHLY" => Freq::Monthly,
                    "YEARLY" => Freq::Yearly,
                    _ => return None, // hourly etc.: not shown
                })
            }
            "INTERVAL" => r.interval = val.parse().unwrap_or(1).max(1),
            "COUNT" => r.count = val.parse().ok(),
            "UNTIL" => r.until = parse_time("", val).map(|t| t.0),
            "BYDAY" => r.by_day = val.split(',').filter_map(weekday).collect(),
            _ => {}
        }
    }
    r.freq = freq?;
    Some(r)
}

/// All VEVENTs of a calendar file.
pub fn parse(text: &str) -> Vec<Event> {
    let mut out = Vec::new();
    let mut cur: Option<(Option<String>, Option<(NaiveDateTime, bool)>, Option<(NaiveDateTime, bool)>, Option<Duration>, Option<Rule>, Vec<NaiveDateTime>, String, Option<NaiveDateTime>, bool)> = None;
    for line in unfold(text) {
        if line == "BEGIN:VEVENT" {
            cur = Some((None, None, None, None, None, Vec::new(), String::new(), None, false));
            continue;
        }
        if line == "END:VEVENT" {
            if let Some((summary, Some((start, all_day)), end, dur, rule, exdates, uid, rid, cancelled)) = cur.take() {
                if cancelled {
                    continue;
                }
                let end = end
                    .map(|e| e.0)
                    .or_else(|| dur.map(|d| start + d))
                    .unwrap_or(if all_day { start + Duration::days(1) } else { start });
                out.push(Event {
                    summary: summary.unwrap_or_else(|| "(no title)".into()),
                    start,
                    end,
                    all_day,
                    rule,
                    exdates,
                    uid,
                    recurrence_id: rid,
                });
            }
            cur = None;
            continue;
        }
        let Some(c) = cur.as_mut() else { continue };
        let Some((head, value)) = line.split_once(':') else { continue };
        let (name, params) = head.split_once(';').unwrap_or((head, ""));
        match name {
            "SUMMARY" => c.0 = Some(unescape(value).trim().to_string()),
            "DTSTART" => c.1 = parse_time(params, value),
            "DTEND" => c.2 = parse_time(params, value),
            "DURATION" => c.3 = parse_duration(value),
            "RRULE" => c.4 = parse_rule(value),
            "EXDATE" => c.5.extend(value.split(',').filter_map(|v| parse_time(params, v).map(|t| t.0))),
            "UID" => c.6 = value.to_string(),
            "RECURRENCE-ID" => c.7 = parse_time(params, value).map(|t| t.0),
            "STATUS" => c.8 = value.trim() == "CANCELLED",
            _ => {}
        }
    }
    out
}

/// "PT1H30M", "P1D", "-PT15M" (sign ignored).
fn parse_duration(v: &str) -> Option<Duration> {
    let v = v.trim().trim_start_matches(['+', '-']).strip_prefix('P')?;
    let mut total = Duration::zero();
    let mut num = String::new();
    for ch in v.chars() {
        match ch {
            'T' => {}
            '0'..='9' => num.push(ch),
            _ => {
                let n: i64 = num.parse().ok()?;
                num.clear();
                total += match ch {
                    'W' => Duration::weeks(n),
                    'D' => Duration::days(n),
                    'H' => Duration::hours(n),
                    'M' => Duration::minutes(n),
                    'S' => Duration::seconds(n),
                    _ => return None,
                };
            }
        }
    }
    Some(total)
}

fn add_months(t: NaiveDateTime, months: i32) -> Option<NaiveDateTime> {
    let m0 = t.year() * 12 + t.month0() as i32 + months;
    let d = NaiveDate::from_ymd_opt(m0.div_euclid(12), m0.rem_euclid(12) as u32 + 1, t.day())?;
    Some(d.and_time(t.time()))
}

/// Occurrences that overlap [from, to), sorted by start. Moved or edited
/// single occurrences (RECURRENCE-ID) replace the repeat's own.
pub fn occurrences(events: &[Event], from: NaiveDateTime, to: NaiveDateTime) -> Vec<Occurrence> {
    let mut out = Vec::new();
    // occurrences replaced by an edited copy: (uid, original start)
    let replaced: Vec<(&str, NaiveDateTime)> =
        events.iter().filter_map(|e| e.recurrence_id.map(|r| (e.uid.as_str(), r))).collect();
    for e in events {
        let len = e.end - e.start;
        let mut push = |s: NaiveDateTime| {
            let end = s + len;
            let end_cmp = if end == s { s + Duration::minutes(1) } else { end };
            if end_cmp > from && s < to {
                out.push(Occurrence { uid: e.uid.clone(), summary: e.summary.clone(), start: s, end, all_day: e.all_day });
            }
        };
        let Some(r) = &e.rule else {
            push(e.start);
            continue;
        };
        if e.recurrence_id.is_some() {
            push(e.start);
            continue;
        }
        let skip = |s: NaiveDateTime| e.exdates.contains(&s) || replaced.iter().any(|(u, t)| *u == e.uid && *t == s);
        let mut n = 0u32;
        let mut emit = |s: NaiveDateTime, push: &mut dyn FnMut(NaiveDateTime)| -> bool {
            if r.until.is_some_and(|u| s > u) || r.count.is_some_and(|c| n >= c) || s >= to {
                return false;
            }
            n += 1;
            if !skip(s) {
                push(s);
            }
            true
        };
        match r.freq {
            Freq::Weekly if !r.by_day.is_empty() => {
                // walk week by week from the Monday of the first week
                let monday = e.start.date() - Duration::days(e.start.weekday().num_days_from_monday() as i64);
                let mut week = 0i64;
                'weeks: loop {
                    for wd in [Weekday::Mon, Weekday::Tue, Weekday::Wed, Weekday::Thu, Weekday::Fri, Weekday::Sat, Weekday::Sun] {
                        if !r.by_day.contains(&wd) {
                            continue;
                        }
                        let d = monday + Duration::days(week * 7 + wd.num_days_from_monday() as i64);
                        let s = d.and_time(e.start.time());
                        if s < e.start {
                            continue;
                        }
                        if !emit(s, &mut push) {
                            break 'weeks;
                        }
                    }
                    week += r.interval as i64;
                    if week > 52 * 30 {
                        break;
                    }
                }
            }
            _ => {
                let mut k = 0i32;
                loop {
                    let s = match r.freq {
                        Freq::Daily => Some(e.start + Duration::days(k as i64 * r.interval as i64)),
                        Freq::Weekly => Some(e.start + Duration::weeks(k as i64 * r.interval as i64)),
                        Freq::Monthly => add_months(e.start, k * r.interval as i32),
                        Freq::Yearly => add_months(e.start, k * 12 * r.interval as i32),
                    };
                    k += 1;
                    if k > 20_000 {
                        break;
                    }
                    // the 31st in a short month: skipped, as the standard says
                    let Some(s) = s else { continue };
                    if !emit(s, &mut push) {
                        break;
                    }
                }
            }
        }
    }
    out.sort_by(|a, b| (a.start, &a.summary).cmp(&(b.start, &b.summary)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(s: &str) -> NaiveDateTime {
        NaiveDateTime::parse_from_str(s, "%Y-%m-%d %H:%M").unwrap()
    }

    const CAL: &str = "BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nUID:a\r\nSUMMARY:Stand-up\\, team\r\nDTSTART;TZID=Europe/Paris:20261207T093000\r\nDTEND;TZID=Europe/Paris:20261207T094500\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,WE,FR;COUNT=6\r\nEXDATE;TZID=Europe/Paris:20261209T093000\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:b\r\nSUMMARY:Birthday of a very long\r\n  name\r\nDTSTART;VALUE=DATE:20261211\r\nEND:VEVENT\r\nBEGIN:VEVENT\r\nUID:a\r\nRECURRENCE-ID;TZID=Europe/Paris:20261211T093000\r\nSUMMARY:Stand-up (moved)\r\nDTSTART;TZID=Europe/Paris:20261211T110000\r\nDURATION:PT30M\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";

    #[test]
    fn reads_and_repeats() {
        let ev = parse(CAL);
        assert_eq!(ev.len(), 3);
        assert_eq!(ev[0].summary, "Stand-up, team");
        assert_eq!(ev[1].summary, "Birthday of a very long name");
        assert!(ev[1].all_day);
        let occ = occurrences(&ev, t("2026-12-07 00:00"), t("2026-12-21 00:00"));
        let s: Vec<(String, NaiveDateTime)> = occ.iter().map(|o| (o.summary.clone(), o.start)).collect();
        assert_eq!(
            s,
            vec![
                ("Stand-up, team".into(), t("2026-12-07 09:30")),
                ("Birthday of a very long name".into(), t("2026-12-11 00:00")),
                ("Stand-up (moved)".into(), t("2026-12-11 11:00")),
                ("Stand-up, team".into(), t("2026-12-14 09:30")),
                ("Stand-up, team".into(), t("2026-12-16 09:30")),
                ("Stand-up, team".into(), t("2026-12-18 09:30")),
            ]
        );
        assert_eq!(occ[2].end, t("2026-12-11 11:30"));
    }

    #[test]
    fn monthly_until() {
        let cal = "BEGIN:VEVENT\nUID:m\nSUMMARY:Rent\nDTSTART:20260131T090000\nRRULE:FREQ=MONTHLY;UNTIL=20260601T000000Z\nEND:VEVENT\n";
        let occ = occurrences(&parse(cal), t("2026-01-01 00:00"), t("2027-01-01 00:00"));
        let days: Vec<u32> = occ.iter().map(|o| o.start.month()).collect();
        assert_eq!(days, vec![1, 3, 5]); // no 31st in Feb, Apr
    }
}

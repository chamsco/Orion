//! Typed events for the calendar: "Dentist Friday 3pm", "Lunch tomorrow
//! 12:30", "Call Léo 15/12 15h", "Rent 1 jan". English and French words.
use chrono::{Datelike, Duration, NaiveDate, NaiveDateTime, NaiveTime, Weekday};

#[derive(Debug, Clone, PartialEq)]
pub struct QuickEvent {
    pub title: String,
    pub start: NaiveDateTime,
    pub end: NaiveDateTime,
    pub all_day: bool,
}

fn weekday(w: &str) -> Option<Weekday> {
    Some(match w {
        "monday" | "mon" | "lundi" | "lun" => Weekday::Mon,
        "tuesday" | "tue" | "tues" | "mardi" | "mar" => Weekday::Tue,
        "wednesday" | "wed" | "mercredi" | "mer" => Weekday::Wed,
        "thursday" | "thu" | "thurs" | "jeudi" | "jeu" => Weekday::Thu,
        "friday" | "fri" | "vendredi" | "ven" => Weekday::Fri,
        "saturday" | "sat" | "samedi" | "sam" => Weekday::Sat,
        "sunday" | "sun" | "dimanche" | "dim" => Weekday::Sun,
        _ => return None,
    })
}

fn month(w: &str) -> Option<u32> {
    let w = w.trim_end_matches('.');
    Some(match w {
        "january" | "jan" | "janvier" | "janv" => 1,
        "february" | "feb" | "février" | "fevrier" | "fév" | "fev" => 2,
        "march" | "mars" => 3,
        "april" | "apr" | "avril" | "avr" => 4,
        "may" | "mai" => 5,
        "june" | "jun" | "juin" => 6,
        "july" | "jul" | "juillet" | "juil" => 7,
        "august" | "aug" | "août" | "aout" => 8,
        "september" | "sep" | "sept" | "septembre" => 9,
        "october" | "oct" | "octobre" => 10,
        "november" | "nov" | "novembre" => 11,
        "december" | "dec" | "décembre" | "decembre" | "déc" => 12,
        _ => return None,
    })
}

/// "3pm", "3:30pm", "15h", "15h30", "15:30", "noon", "midi".
fn time(w: &str) -> Option<NaiveTime> {
    match w {
        "noon" | "midi" => return NaiveTime::from_hms_opt(12, 0, 0),
        "midnight" | "minuit" => return NaiveTime::from_hms_opt(0, 0, 0),
        _ => {}
    }
    let (body, pm, am) = if let Some(b) = w.strip_suffix("pm") {
        (b, true, false)
    } else if let Some(b) = w.strip_suffix("am") {
        (b, false, true)
    } else {
        (w, false, false)
    };
    let (h, m) = if let Some((h, m)) = body.split_once([':', 'h']) {
        (h.parse::<u32>().ok()?, if m.is_empty() { 0 } else { m.parse::<u32>().ok()? })
    } else if pm || am {
        (body.parse::<u32>().ok()?, 0)
    } else {
        return None;
    };
    let h = match (pm, am, h) {
        (true, _, 12) => 12,
        (true, _, h) => h + 12,
        (_, true, 12) => 0,
        (_, _, h) => h,
    };
    NaiveTime::from_hms_opt(h, m, 0)
}

/// "15/12", "15/12/2027", "2026-12-15".
fn numeric_date(w: &str, today: NaiveDate) -> Option<NaiveDate> {
    if let Ok(d) = NaiveDate::parse_from_str(w, "%Y-%m-%d") {
        return Some(d);
    }
    let parts: Vec<&str> = w.split(['/', '.']).collect();
    if parts.len() < 2 || parts.len() > 3 {
        return None;
    }
    let d: u32 = parts[0].parse().ok()?;
    let m: u32 = parts[1].parse().ok()?;
    let y: i32 = match parts.get(2) {
        Some(y) => {
            let y: i32 = y.parse().ok()?;
            if y < 100 { 2000 + y } else { y }
        }
        None => today.year(),
    };
    let date = NaiveDate::from_ymd_opt(y, m, d)?;
    // no year given and already past: next year
    if parts.len() == 2 && date < today {
        return NaiveDate::from_ymd_opt(y + 1, m, d);
    }
    Some(date)
}

pub fn parse(text: &str, now: NaiveDateTime) -> Option<QuickEvent> {
    let today = now.date();
    let words: Vec<&str> = text.split_whitespace().collect();
    let low: Vec<String> = words.iter().map(|w| w.to_lowercase().trim_matches(|c: char| c == ',' || c == ';').to_string()).collect();
    let mut used = vec![false; words.len()];
    let mut date: Option<NaiveDate> = None;
    let mut at: Option<NaiveTime> = None;
    let mut i = 0;
    while i < low.len() {
        let w = low[i].as_str();
        if date.is_none() {
            let d = match w {
                "today" | "aujourd'hui" | "auj" => Some(today),
                "tomorrow" | "demain" => Some(today + Duration::days(1)),
                _ => None,
            };
            if let Some(d) = d {
                date = Some(d);
                used[i] = true;
                i += 1;
                continue;
            }
            if let Some(wd) = weekday(w) {
                let ahead = (wd.num_days_from_monday() as i64 - today.weekday().num_days_from_monday() as i64).rem_euclid(7);
                date = Some(today + Duration::days(ahead));
                used[i] = true;
                i += 1;
                continue;
            }
            if let Some(d) = numeric_date(w, today) {
                date = Some(d);
                used[i] = true;
                i += 1;
                continue;
            }
            // "15 dec" / "dec 15"
            if let (Ok(day), Some(m)) = (w.parse::<u32>(), low.get(i + 1).and_then(|n| month(n))) {
                if let Some(d) = NaiveDate::from_ymd_opt(today.year(), m, day) {
                    date = Some(if d < today { d.with_year(today.year() + 1).unwrap_or(d) } else { d });
                    used[i] = true;
                    used[i + 1] = true;
                    i += 2;
                    continue;
                }
            }
            if let (Some(m), Some(Ok(day))) = (month(w), low.get(i + 1).map(|n| n.parse::<u32>())) {
                if let Some(d) = NaiveDate::from_ymd_opt(today.year(), m, day) {
                    date = Some(if d < today { d.with_year(today.year() + 1).unwrap_or(d) } else { d });
                    used[i] = true;
                    used[i + 1] = true;
                    i += 2;
                    continue;
                }
            }
        }
        if at.is_none() {
            if let Some(t) = time(w) {
                at = Some(t);
                used[i] = true;
                // "at 3" style: drop a lone "at"/"à" before it
                if i > 0 && matches!(low[i - 1].as_str(), "at" | "à" | "a" | "@") {
                    used[i - 1] = true;
                }
                i += 1;
                continue;
            }
        }
        i += 1;
    }
    if date.is_none() && at.is_none() {
        return None;
    }
    // filler words next to the date
    for (k, w) in low.iter().enumerate() {
        if matches!(w.as_str(), "on" | "le" | "this" | "ce" | "next" | "prochain") {
            let near = (k + 1 < used.len() && used[k + 1]) || (k > 0 && used[k - 1]);
            if near {
                used[k] = true;
            }
        }
    }
    let title: String = words.iter().zip(&used).filter(|(_, u)| !**u).map(|(w, _)| *w).collect::<Vec<_>>().join(" ");
    let title = title.trim().trim_end_matches(['-', ',', ':']).trim().to_string();
    let title = if title.is_empty() { "Event".to_string() } else { title };
    let mut d = date.unwrap_or(today);
    Some(match at {
        Some(t) => {
            // a weekday or a bare time already past today: the next one
            if d == today && t <= now.time() && date.map_or(true, |_| !low.iter().any(|w| w == "today" || w == "aujourd'hui")) {
                d += Duration::days(if date.is_some() && low.iter().any(|w| weekday(w).is_some()) { 7 } else { 1 });
            }
            let start = d.and_time(t);
            QuickEvent { title, start, end: start + Duration::hours(1), all_day: false }
        }
        None => {
            let start = d.and_time(NaiveTime::MIN);
            QuickEvent { title, start, end: start + Duration::days(1), all_day: true }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> NaiveDateTime {
        // Friday 11 December 2026, 13:00
        NaiveDate::from_ymd_opt(2026, 12, 11).unwrap().and_hms_opt(13, 0, 0).unwrap()
    }
    fn at(d: u32, h: u32, m: u32) -> NaiveDateTime {
        NaiveDate::from_ymd_opt(2026, 12, d).unwrap().and_hms_opt(h, m, 0).unwrap()
    }

    #[test]
    fn english() {
        let e = parse("Dentist Friday 3pm", now()).unwrap();
        assert_eq!((e.title.as_str(), e.start), ("Dentist", at(11, 15, 0)));
        let e = parse("Lunch with Léo tomorrow at 12:30", now()).unwrap();
        assert_eq!((e.title.as_str(), e.start), ("Lunch with Léo", at(12, 12, 30)));
        let e = parse("Gym monday", now()).unwrap();
        assert!(e.all_day);
        assert_eq!(e.start, at(14, 0, 0));
        // Friday 9am has passed: next Friday
        let e = parse("Standup friday 9am", now()).unwrap();
        assert_eq!(e.start, at(18, 9, 0));
    }

    #[test]
    fn french_and_dates() {
        let e = parse("Appel Léo 15/12 15h30", now()).unwrap();
        assert_eq!((e.title.as_str(), e.start), ("Appel Léo", at(15, 15, 30)));
        let e = parse("Dîner demain 20h", now()).unwrap();
        assert_eq!((e.title.as_str(), e.start), ("Dîner", at(12, 20, 0)));
        let e = parse("Loyer 1 jan", now()).unwrap();
        assert_eq!(e.start.date(), NaiveDate::from_ymd_opt(2027, 1, 1).unwrap());
        assert!(parse("just some words", now()).is_none());
    }
}

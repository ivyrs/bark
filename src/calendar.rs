//! Calendar events from vdirsyncer's local storage (what khal reads).
//!
//! A small iCalendar reader: VEVENTs with DTSTART, SUMMARY, STATUS, EXDATE
//! and RRULE (FREQ, INTERVAL, COUNT, UNTIL, and BYDAY on weekly rules). An
//! event whose rule uses anything else shows only its first occurrence.

use jiff::ToSpan;
use jiff::civil::{Date, DateTime, Time, Weekday};
use jiff::tz::TimeZone;
use std::fs;
use std::path::Path;

/// A runaway guard for expanding rules.
const MAX_STEPS: usize = 20_000;

#[derive(Clone, Debug)]
pub enum Start {
    AllDay(Date),
    /// Civil time in the event's own zone.
    At(DateTime, TimeZone),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Freq {
    Daily,
    Weekly,
    Monthly,
    Yearly,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    freq: Freq,
    interval: i32,
    count: Option<usize>,
    /// Civil time in the event's own zone.
    until: Option<DateTime>,
    by_day: Vec<Weekday>,
}

#[derive(Clone, Debug)]
pub struct Event {
    pub calendar: String,
    pub summary: String,
    pub start: Start,
    pub rule: Option<Rule>,
    /// Excluded starts, civil time in the event's own zone.
    pub exdates: Vec<DateTime>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Occurrence {
    pub date: Date,
    /// `None` for all-day events.
    pub time: Option<Time>,
    pub summary: String,
    pub calendar: String,
}

/// One row of the month grid, Monday first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Week {
    pub number: i8,
    pub days: [Date; 7],
}

struct Line {
    name: String,
    params: Vec<(String, String)>,
    value: String,
}

impl Line {
    fn param(&self, name: &str) -> Option<&str> {
        self.params
            .iter()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.as_str())
    }
}

/// Joins folded lines (continuations start with a space or tab).
fn unfold(text: &str) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    for raw in text.lines() {
        if let Some(rest) = raw.strip_prefix([' ', '\t']) {
            if let Some(last) = lines.last_mut() {
                last.push_str(rest);
            }
        } else if !raw.is_empty() {
            lines.push(raw.to_owned());
        }
    }
    lines
}

fn parse_line(line: &str) -> Option<Line> {
    // The value starts after the first ':' outside a quoted parameter.
    let mut quoted = false;
    let (colon, _) = line.char_indices().find(|&(_, c)| {
        if c == '"' {
            quoted = !quoted;
        }
        c == ':' && !quoted
    })?;
    let (head, value) = (&line[..colon], &line[colon + 1..]);
    let mut parts = head.split(';');
    let name = parts.next()?.to_ascii_uppercase();
    let params = parts
        .filter_map(|part| part.split_once('='))
        .map(|(key, value)| (key.to_ascii_uppercase(), value.trim_matches('"').to_owned()))
        .collect();

    Some(Line {
        name,
        params,
        value: value.to_owned(),
    })
}

fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('n' | 'N') => out.push(' '),
                Some(other) => out.push(other),
                None => {}
            }
        } else {
            out.push(c);
        }
    }
    out
}

fn digits(text: &str, len: usize) -> bool {
    text.len() == len && text.bytes().all(|b| b.is_ascii_digit())
}

/// `YYYYMMDD`.
fn parse_date(text: &str) -> Option<Date> {
    if !digits(text, 8) {
        return None;
    }
    Date::new(
        text[..4].parse().ok()?,
        text[4..6].parse().ok()?,
        text[6..8].parse().ok()?,
    )
    .ok()
}

/// `YYYYMMDDTHHMMSS[Z]`: the civil time and whether it is UTC.
fn parse_datetime(text: &str) -> Option<(DateTime, bool)> {
    let (text, utc) = match text.strip_suffix('Z') {
        Some(text) => (text, true),
        None => (text, false),
    };
    let (date, time) = text.split_once('T')?;
    if !digits(time, 6) {
        return None;
    }
    let time = Time::new(
        time[..2].parse().ok()?,
        time[2..4].parse().ok()?,
        time[4..6].parse().ok()?,
        0,
    )
    .ok()?;
    Some((DateTime::from_parts(parse_date(date)?, time), utc))
}

fn zone_for(utc: bool, tzid: Option<&str>, local: &TimeZone) -> TimeZone {
    if utc {
        return TimeZone::UTC;
    }
    tzid.and_then(|name| TimeZone::get(name).ok())
        .unwrap_or_else(|| local.clone())
}

fn parse_start(line: &Line, local: &TimeZone) -> Option<Start> {
    if line.param("VALUE") == Some("DATE") || digits(&line.value, 8) {
        return parse_date(&line.value).map(Start::AllDay);
    }
    let (at, utc) = parse_datetime(&line.value)?;
    Some(Start::At(at, zone_for(utc, line.param("TZID"), local)))
}

/// A DATE or DATE-TIME value as civil time in `zone`.
fn civil_in(value: &str, tzid: Option<&str>, zone: &TimeZone) -> Option<DateTime> {
    if let Some(date) = parse_date(value) {
        return Some(DateTime::from_parts(date, Time::midnight()));
    }
    let (at, utc) = parse_datetime(value)?;
    if !utc && tzid.is_none() {
        return Some(at);
    }
    let from = zone_for(utc, tzid, zone);
    Some(
        at.to_zoned(from)
            .ok()?
            .with_time_zone(zone.clone())
            .datetime(),
    )
}

fn weekday(code: &str) -> Option<Weekday> {
    Some(match code {
        "MO" => Weekday::Monday,
        "TU" => Weekday::Tuesday,
        "WE" => Weekday::Wednesday,
        "TH" => Weekday::Thursday,
        "FR" => Weekday::Friday,
        "SA" => Weekday::Saturday,
        "SU" => Weekday::Sunday,
        _ => return None,
    })
}

/// `None` when the rule uses parts this reader doesn't understand.
fn parse_rule(value: &str, zone: &TimeZone) -> Option<Rule> {
    let mut freq = None;
    let mut rule = Rule {
        freq: Freq::Daily,
        interval: 1,
        count: None,
        until: None,
        by_day: Vec::new(),
    };

    for part in value.split(';') {
        let (key, val) = part.split_once('=')?;
        match key.to_ascii_uppercase().as_str() {
            "FREQ" => {
                freq = Some(match val {
                    "DAILY" => Freq::Daily,
                    "WEEKLY" => Freq::Weekly,
                    "MONTHLY" => Freq::Monthly,
                    "YEARLY" => Freq::Yearly,
                    _ => return None,
                });
            }
            "INTERVAL" => rule.interval = val.parse().ok().filter(|&n: &i32| n > 0)?,
            "COUNT" => rule.count = Some(val.parse().ok()?),
            "UNTIL" => {
                rule.until = Some(match parse_date(val) {
                    // A date-only UNTIL includes that whole day.
                    Some(date) => DateTime::from_parts(date, Time::MAX),
                    None => civil_in(val, None, zone)?,
                });
            }
            "BYDAY" => rule.by_day = val.split(',').map(weekday).collect::<Option<_>>()?,
            "WKST" => {}
            _ => return None,
        }
    }

    rule.freq = freq?;
    // BYDAY is only understood on weekly rules.
    if !rule.by_day.is_empty() && rule.freq != Freq::Weekly {
        return None;
    }
    Some(rule)
}

/// The dates rule period `k` contributes, in order; `None` past the
/// representable range.
fn period_dates(start: Date, rule: &Rule, k: i32) -> Option<Vec<Date>> {
    let step = k.checked_mul(rule.interval)?;
    match rule.freq {
        Freq::Daily => start
            .checked_add(i64::from(step).days())
            .ok()
            .map(|d| vec![d]),
        Freq::Weekly => {
            let back = i64::from(start.weekday().to_monday_zero_offset());
            let week = start
                .checked_sub(back.days())
                .ok()?
                .checked_add((i64::from(step) * 7).days())
                .ok()?;
            let mut offsets: Vec<i8> = if rule.by_day.is_empty() {
                vec![start.weekday().to_monday_zero_offset()]
            } else {
                rule.by_day
                    .iter()
                    .map(|d| d.to_monday_zero_offset())
                    .collect()
            };
            offsets.sort_unstable();
            offsets.dedup();
            Some(
                offsets
                    .into_iter()
                    .filter_map(|offset| week.checked_add(i64::from(offset).days()).ok())
                    .filter(|date| *date >= start)
                    .collect(),
            )
        }
        // Months and years without the start's day are skipped (RFC 5545).
        Freq::Monthly => {
            let index = i32::from(start.year()) * 12 + i32::from(start.month()) - 1 + step;
            let year = i16::try_from(index.div_euclid(12)).ok()?;
            let month = i8::try_from(index.rem_euclid(12) + 1).ok()?;
            Some(
                Date::new(year, month, start.day())
                    .ok()
                    .into_iter()
                    .collect(),
            )
        }
        Freq::Yearly => {
            let year = i16::try_from(i32::from(start.year()) + step).ok()?;
            Some(
                Date::new(year, start.month(), start.day())
                    .ok()
                    .into_iter()
                    .collect(),
            )
        }
    }
}

/// The starts `rule` generates from `start`, up to the date `last`.
fn candidates(start: DateTime, rule: &Rule, last: Date) -> Vec<DateTime> {
    let mut out = Vec::new();
    for k in 0..MAX_STEPS {
        let Some(dates) = i32::try_from(k)
            .ok()
            .and_then(|k| period_dates(start.date(), rule, k))
        else {
            break;
        };
        for date in dates {
            let at = DateTime::from_parts(date, start.time());
            if date > last || rule.until.is_some_and(|until| at > until) {
                return out;
            }
            out.push(at);
            if rule.count.is_some_and(|count| out.len() >= count) {
                return out;
            }
        }
    }
    out
}

/// Occurrences of `event` whose local date falls in `from..=to`.
pub fn occurrences(event: &Event, from: Date, to: Date, local: &TimeZone) -> Vec<Occurrence> {
    let (start, zone) = match &event.start {
        Start::AllDay(date) => (DateTime::from_parts(*date, Time::midnight()), None),
        Start::At(at, zone) => (*at, Some(zone)),
    };
    // A day of slack: converting zones can move an occurrence's date.
    let last = to.tomorrow().unwrap_or(to);
    let starts = match &event.rule {
        Some(rule) => candidates(start, rule, last),
        None => vec![start],
    };

    starts
        .into_iter()
        .filter(|at| !event.exdates.contains(at))
        .filter_map(|at| {
            let (date, time) = match zone {
                None => (at.date(), None),
                Some(zone) => {
                    let here = at
                        .to_zoned(zone.clone())
                        .ok()?
                        .with_time_zone(local.clone());
                    (here.date(), Some(here.time()))
                }
            };
            (from <= date && date <= to).then(|| Occurrence {
                date,
                time,
                summary: event.summary.clone(),
                calendar: event.calendar.clone(),
            })
        })
        .collect()
}

fn event(lines: &[Line], calendar: &str, local: &TimeZone) -> Option<Event> {
    let find = |name: &str| lines.iter().find(|line| line.name == name);
    if find("STATUS").is_some_and(|line| line.value.eq_ignore_ascii_case("CANCELLED")) {
        return None;
    }

    let start = parse_start(find("DTSTART")?, local)?;
    let zone = match &start {
        Start::AllDay(_) => local.clone(),
        Start::At(_, zone) => zone.clone(),
    };
    let summary = find("SUMMARY").map_or_else(|| "(untitled)".to_owned(), |l| unescape(&l.value));

    let rule = match find("RRULE") {
        Some(line) => {
            let rule = parse_rule(&line.value, &zone);
            if rule.is_none() {
                eprintln!(
                    "calendar: unsupported repeat in {summary:?} ({}); showing it once",
                    line.value
                );
            }
            rule
        }
        None => None,
    };

    let exdates = lines
        .iter()
        .filter(|line| line.name == "EXDATE")
        .flat_map(|line| {
            line.value
                .split(',')
                .filter_map(|value| civil_in(value, line.param("TZID"), &zone))
                .collect::<Vec<_>>()
        })
        .collect();

    Some(Event {
        calendar: calendar.to_owned(),
        summary,
        start,
        rule,
        exdates,
    })
}

/// The events in one `.ics` file (alarms and other nested parts skipped).
pub fn parse_events(text: &str, calendar: &str, local: &TimeZone) -> Vec<Event> {
    let mut events = Vec::new();
    let mut current: Option<Vec<Line>> = None;
    let mut nested = 0_usize;

    for raw in unfold(text) {
        let Some(line) = parse_line(&raw) else {
            continue;
        };
        let begin = line.name == "BEGIN";
        let end = line.name == "END";

        match &mut current {
            None if begin && line.value.eq_ignore_ascii_case("VEVENT") => {
                current = Some(Vec::new());
            }
            Some(_) if begin => nested += 1,
            Some(_) if end && nested > 0 => nested -= 1,
            Some(_) if end => {
                if let Some(lines) = current.take() {
                    events.extend(event(&lines, calendar, local));
                }
            }
            Some(lines) if nested == 0 => lines.push(line),
            None | Some(_) => {}
        }
    }
    events
}

/// Every event under `root`: each directory holding `.ics` files is a
/// calendar named after the directory. Calendars in `hide` are skipped.
pub fn load(root: &Path, hide: &[String], local: &TimeZone) -> Vec<Event> {
    let mut events = Vec::new();
    let mut dirs = vec![(root.to_path_buf(), 0_u8)];

    while let Some((dir, depth)) = dirs.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        let name = dir
            .file_name()
            .map_or_default(|name| name.to_string_lossy().into_owned());
        let hidden = hide.contains(&name);

        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if depth < 3 && !entry.file_name().to_string_lossy().starts_with('.') {
                    dirs.push((path, depth + 1));
                }
            } else if !hidden
                && path.extension().is_some_and(|ext| ext == "ics")
                && let Ok(text) = fs::read_to_string(&path)
            {
                events.extend(parse_events(&text, &name, local));
            }
        }
    }
    events
}

/// The weeks (Monday first) covering `month`'s month.
pub fn month_weeks(month: Date) -> Vec<Week> {
    let first = month.first_of_month();
    let last = month.last_of_month();
    let back = i64::from(first.weekday().to_monday_zero_offset());
    let mut monday = first.checked_sub(back.days()).unwrap_or(first);
    let mut weeks = Vec::new();

    while monday <= last && weeks.len() < 6 {
        let mut days = [monday; 7];
        for (offset, day) in (0_i64..).zip(days.iter_mut()) {
            *day = monday.checked_add(offset.days()).unwrap_or(monday);
        }
        weeks.push(Week {
            number: monday.iso_week_date().week(),
            days,
        });
        match monday.checked_add(7.days()) {
            Ok(next) => monday = next,
            Err(_) => break,
        }
    }
    weeks
}

/// Up to `limit` occurrences from now over `days` days, soonest first; all-day
/// events lead their day.
pub fn upcoming(
    events: &[Event],
    now: DateTime,
    days: i64,
    limit: usize,
    local: &TimeZone,
) -> Vec<Occurrence> {
    let today = now.date();
    let to = today.checked_add((days - 1).days()).unwrap_or(today);
    let mut all: Vec<Occurrence> = events
        .iter()
        .flat_map(|event| occurrences(event, today, to, local))
        // Timed events that already started today are gone.
        .filter(|o| !(o.date == today && o.time.is_some_and(|t| t < now.time())))
        .collect();
    all.sort_by(|a, b| (a.date, a.time, &a.summary).cmp(&(b.date, b.time, &b.summary)));
    all.truncate(limit);
    all
}

/// `TODAY`, `TOMORROW`, or `MON 14 DEC`.
pub fn day_label(date: Date, today: Date) -> String {
    if date == today {
        "TODAY".to_owned()
    } else if today.tomorrow().is_ok_and(|tomorrow| tomorrow == date) {
        "TOMORROW".to_owned()
    } else {
        date.strftime("%a %-d %b").to_string().to_uppercase()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use jiff::civil::{date, time};

    fn london() -> TimeZone {
        TimeZone::get("Europe/London").unwrap_or(TimeZone::UTC)
    }

    fn ics(body: &str) -> String {
        format!("BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\n{body}\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n")
    }

    fn one(body: &str) -> Event {
        let mut events = parse_events(&ics(body), "personal", &london());
        assert_eq!(events.len(), 1, "expected exactly one event");
        events.remove(0)
    }

    fn dates(event: &Event, from: Date, to: Date) -> Vec<Date> {
        occurrences(event, from, to, &london())
            .into_iter()
            .map(|o| o.date)
            .collect()
    }

    #[test]
    fn unfolds_and_unescapes() {
        let event = one(
            "SUMMARY:Morning routine (no phone\\, coffee/\r\n walk)\r\nDTSTART;VALUE=DATE:20261210",
        );
        assert_eq!(event.summary, "Morning routine (no phone, coffee/walk)");
        assert_eq!(event.calendar, "personal");
    }

    #[test]
    fn alarms_and_todos_are_not_events() {
        let text = "BEGIN:VCALENDAR\r\nBEGIN:VTODO\r\nSUMMARY:task\r\nDTSTART;VALUE=DATE:20261210\r\nEND:VTODO\r\nBEGIN:VEVENT\r\nSUMMARY:real\r\nDTSTART;VALUE=DATE:20261210\r\nBEGIN:VALARM\r\nTRIGGER:-PT5M\r\nSUMMARY:alarm\r\nEND:VALARM\r\nEND:VEVENT\r\nEND:VCALENDAR\r\n";
        let events = parse_events(text, "c", &london());
        assert_eq!(events.len(), 1);
        assert_eq!(events[0].summary, "real");
    }

    #[test]
    fn weekly_byday_with_exdate() {
        // Ivy's routine shape: every day but Thursday, one Friday excluded.
        let event = one(
            "SUMMARY:routine\r\nDTSTART;TZID=Europe/London:20260727T073000\r\nRRULE:FREQ=WEEKLY;BYDAY=MO,TU,WE,FR,SA,SU\r\nEXDATE;TZID=Europe/London:20260731T073000",
        );
        assert_eq!(
            dates(&event, date(2026, 7, 27), date(2026, 8, 2)),
            vec![
                date(2026, 7, 27),
                date(2026, 7, 28),
                date(2026, 7, 29),
                date(2026, 8, 1),
                date(2026, 8, 2)
            ]
        );
        let first = &occurrences(&event, date(2026, 7, 27), date(2026, 7, 27), &london())[0];
        assert_eq!(first.time, Some(time(7, 30, 0, 0)));
    }

    #[test]
    fn monthly_skips_short_months() {
        let event = one("SUMMARY:rent\r\nDTSTART;VALUE=DATE:20260131\r\nRRULE:FREQ=MONTHLY");
        assert_eq!(
            dates(&event, date(2026, 1, 1), date(2026, 5, 31)),
            vec![date(2026, 1, 31), date(2026, 3, 31), date(2026, 5, 31)]
        );
    }

    #[test]
    fn yearly_all_day() {
        let event = one("SUMMARY:birthday\r\nDTSTART;VALUE=DATE:20001214\r\nRRULE:FREQ=YEARLY");
        let found = occurrences(&event, date(2026, 12, 1), date(2026, 12, 31), &london());
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].date, found[0].time), (date(2026, 12, 14), None));
    }

    #[test]
    fn count_and_until_end_the_rule() {
        let counted = one("SUMMARY:x\r\nDTSTART:20260101T100000\r\nRRULE:FREQ=DAILY;COUNT=3");
        assert_eq!(
            dates(&counted, date(2026, 1, 1), date(2026, 1, 31)).len(),
            3
        );
        let until = one("SUMMARY:x\r\nDTSTART:20260101T100000\r\nRRULE:FREQ=DAILY;UNTIL=20260103");
        assert_eq!(
            dates(&until, date(2026, 1, 1), date(2026, 1, 31)),
            vec![date(2026, 1, 1), date(2026, 1, 2), date(2026, 1, 3)]
        );
    }

    #[test]
    fn interval_skips_periods() {
        let event = one("SUMMARY:x\r\nDTSTART;VALUE=DATE:20260101\r\nRRULE:FREQ=WEEKLY;INTERVAL=2");
        assert_eq!(
            dates(&event, date(2026, 1, 1), date(2026, 1, 31)),
            vec![date(2026, 1, 1), date(2026, 1, 15), date(2026, 1, 29)]
        );
    }

    #[test]
    fn utc_converts_to_local() {
        let event = one("SUMMARY:x\r\nDTSTART:20260710T120000Z");
        let found = occurrences(&event, date(2026, 7, 10), date(2026, 7, 10), &london());
        assert_eq!(found[0].time, Some(time(13, 0, 0, 0)));
    }

    #[test]
    fn unsupported_rule_shows_first_only() {
        let event =
            one("SUMMARY:x\r\nDTSTART;VALUE=DATE:20260101\r\nRRULE:FREQ=MONTHLY;BYMONTHDAY=1,15");
        assert_eq!(
            dates(&event, date(2026, 1, 1), date(2026, 12, 31)),
            vec![date(2026, 1, 1)]
        );
    }

    #[test]
    fn cancelled_events_are_skipped() {
        let text = ics("SUMMARY:x\r\nSTATUS:CANCELLED\r\nDTSTART;VALUE=DATE:20260101");
        assert!(parse_events(&text, "c", &london()).is_empty());
    }

    #[test]
    fn december_2026_grid() {
        let weeks = month_weeks(date(2026, 12, 10));
        assert_eq!(weeks.len(), 5);
        assert_eq!(weeks[0].days[0], date(2026, 11, 30));
        assert_eq!(weeks[0].number, 49);
        assert_eq!(weeks[4].number, 53);
        assert_eq!(weeks[4].days[6], date(2027, 1, 3));
    }

    #[test]
    fn upcoming_orders_limits_and_drops_started() {
        let events: Vec<Event> = [
            "SUMMARY:later\r\nDTSTART:20261210T190000",
            "SUMMARY:gone\r\nDTSTART:20261210T080000",
            "SUMMARY:all day\r\nDTSTART;VALUE=DATE:20261210",
            "SUMMARY:tomorrow\r\nDTSTART:20261211T090000",
            "SUMMARY:next week\r\nDTSTART:20261218T090000",
        ]
        .iter()
        .map(|body| one(body))
        .collect();
        let now = DateTime::from_parts(date(2026, 12, 10), time(12, 0, 0, 0));
        let titles = |limit| -> Vec<String> {
            upcoming(&events, now, 7, limit, &london())
                .into_iter()
                .map(|o| o.summary)
                .collect()
        };
        assert_eq!(titles(10), vec!["all day", "later", "tomorrow"]);
        assert_eq!(titles(2), vec!["all day", "later"]);
    }

    #[test]
    fn day_labels() {
        let today = date(2026, 12, 10);
        assert_eq!(day_label(today, today), "TODAY");
        assert_eq!(day_label(date(2026, 12, 11), today), "TOMORROW");
        assert_eq!(day_label(date(2026, 12, 14), today), "MON 14 DEC");
    }
}

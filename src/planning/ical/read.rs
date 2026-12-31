use super::super::model::{Event, Frequency, Trigger, Wall};
use super::{MAX_BYTES, MAX_EVENTS, recurrence::*};
use anyhow::{Context, Result, bail, ensure};
use chrono::{Datelike, Duration, NaiveDate, Timelike};
use std::{collections::HashSet, sync::Arc};

fn unescape(input: &str) -> Result<String> {
    let mut result = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            let decoded = match chars.next() {
                Some('n' | 'N') => '\n',
                Some(v @ (',' | ';' | '\\' | ':')) => v,
                Some(other) => {
                    result.push('\\');
                    other
                }
                None => bail!("Incomplete text escape"),
            };
            result.push(decoded);
        } else {
            result.push(c);
        }
    }
    Ok(result)
}

struct Prop<'a> {
    name: String,
    value: &'a str,
    zone: Option<&'a str>,
    date: Option<bool>,
}
impl<'a> Prop<'a> {
    fn parse(line: &'a str) -> Result<Self> {
        let mut quote = false;
        let index = line
            .find(|c| {
                if c == '"' {
                    quote = !quote;
                }
                c == ':' && !quote
            })
            .context("Missing property colon")?;
        let mut head = line[..index].split(';');
        let name = head.next().unwrap_or_default().to_ascii_uppercase();
        let mut p = Self {
            name,
            value: &line[index + 1..],
            zone: None,
            date: None,
        };
        for param in head {
            let Some((key, v)) = param.split_once('=') else {
                continue;
            };
            let v = v.trim_matches('"');
            ensure!(
                !(p.name == "RECURRENCE-ID" && key.eq_ignore_ascii_case("RANGE")),
                "Range recurrence overrides are unsupported"
            );
            if key.eq_ignore_ascii_case("TZID") {
                ensure!(p.zone.replace(v).is_none() && !v.is_empty(), "Invalid TZID");
            } else if key.eq_ignore_ascii_case("VALUE") {
                if v.eq_ignore_ascii_case("DATE") {
                    p.date = Some(true);
                }
                if v.eq_ignore_ascii_case("DATE-TIME") {
                    p.date = Some(false);
                }
            }
        }
        Ok(p)
    }
    fn parse_time(&self, text: &str) -> Result<(Wall, Zone, bool)> {
        let value = text.trim();
        let date = value.len() == 8;
        ensure!(
            self.date.is_none_or(|d| d == date),
            "Calendar VALUE mismatch"
        );
        ensure!(
            !date || self.zone.is_none(),
            "Date fields cannot have a time zone"
        );
        let utc = value.ends_with('Z');
        ensure!(!utc || self.zone.is_none(), "Use either UTC or TZID");
        let zone = if utc {
            Zone::Utc
        } else {
            Zone::try_from(self.zone.unwrap_or("").to_owned())?
        };
        let s = value.trim_end_matches('Z');
        let t = if date {
            NaiveDate::parse_from_str(s, "%Y%m%d")?
                .and_hms_opt(0, 0, 0)
                .unwrap()
        } else {
            ensure!(s.len() == 15 || s.len() == 13, "Expected YYYYMMDDTHHMMSS");
            Wall::parse_from_str(
                s,
                if s.len() == 15 {
                    "%Y%m%dT%H%M%S"
                } else {
                    "%Y%m%dT%H%M"
                },
            )?
        };
        ensure!(
            (1..=9998).contains(&t.year()) && t.nanosecond() == 0,
            "Invalid calendar date or time"
        );
        if !date {
            zone.local(t)?;
        }
        Ok((t, zone, date))
    }
}

fn weekday(code: &str) -> Result<u8> {
    DAYS.iter()
        .position(|d| *d == code)
        .map(|i| i as u8)
        .context("Invalid weekday")
}
fn parse_rule(value: &str) -> Result<Rule> {
    let mut seen = HashSet::new();
    let mut r = Rule::default();
    let upper = value.to_ascii_uppercase();
    for item in upper.split(';') {
        let (key, part) = item.split_once('=').context("Invalid RRULE")?;
        ensure!(seen.insert(key), "Duplicate {key} in RRULE");
        match key {
            "FREQ" => {
                r.freq = match part {
                    "DAILY" => Frequency::Daily,
                    "WEEKLY" => Frequency::Weekly,
                    "MONTHLY" => Frequency::Monthly,
                    "YEARLY" => Frequency::Yearly,
                    _ => bail!("Unsupported RRULE frequency {part}"),
                }
            }
            "INTERVAL" => r.interval = part.parse()?,
            "COUNT" => r.count = Some(part.parse()?),
            "UNTIL" => r.until = Some(part.to_owned()),
            "WKST" => r.wkst = weekday(part)?,
            "BYDAY" => {
                for value in part.split(',') {
                    ensure!(value.is_ascii() && value.len() >= 2, "Invalid BYDAY");
                    let (n, day) = value.split_at(value.len() - 2);
                    let n = if n.is_empty() {
                        0
                    } else {
                        let n = n.parse::<i8>()?;
                        ensure!(n != 0, "Ordinal cannot be zero");
                        n
                    };
                    r.weekdays.push((n, weekday(day)?));
                }
            }
            "BYMONTHDAY" => {
                for d in part.split(',') {
                    r.monthdays.push(d.parse()?);
                }
            }
            "BYMONTH" => {
                for m in part.split(',') {
                    r.months.push(m.parse()?);
                }
            }
            _ => bail!("Unsupported RRULE property {key}"),
        }
    }
    ensure!(seen.contains("FREQ"), "Missing RRULE frequency");
    r.validate()?;
    Ok(r)
}
fn duration(value: &str, all_day: bool) -> Result<Duration> {
    let raw = value
        .strip_prefix('+')
        .unwrap_or(value)
        .strip_prefix('P')
        .context("Invalid DURATION")?;
    let mut seconds = 0i64;
    let mut in_time = false;
    let mut num = None::<i64>;
    let mut previous = 0;
    for c in raw.chars() {
        if c == 'T' {
            ensure!(
                !all_day && !in_time && num.is_none(),
                "Invalid duration time"
            );
            in_time = true;
        } else if let Some(d) = c.to_digit(10) {
            let n = num.unwrap_or(0) * 10 + d as i64;
            ensure!(n <= 315360000, "Duration exceeds ten years");
            num = Some(n);
        } else {
            let (order, mult) = match (c, in_time) {
                ('W', false) => (1, 604800),
                ('D', false) => (2, 86400),
                ('H', true) => (3, 3600),
                ('M', true) => (4, 60),
                ('S', true) => (5, 1),
                _ => bail!("Invalid duration"),
            };
            ensure!(order > previous && previous != 1, "Invalid duration order");
            previous = order;
            seconds += num.take().context("Missing duration value")? * mult;
        }
    }
    ensure!(
        num.is_none() && !raw.ends_with('T') && (1..=315360000).contains(&seconds),
        "Invalid DURATION"
    );
    Ok(Duration::seconds(seconds))
}
fn parse_one(props: &[Prop<'_>], budget: &mut usize) -> Result<Option<Event>> {
    let find = |name: &str| props.iter().find(|p| p.name == name);
    let value = |key: &str| find(key).map_or("", |p| p.value);
    if value("STATUS").eq_ignore_ascii_case("CANCELLED") {
        return Ok(None);
    }
    let mut unique = HashSet::new();
    for p in props {
        if matches!(
            p.name.as_str(),
            "DTSTART" | "DTEND" | "UID" | "RRULE" | "DURATION" | "SUMMARY" | "RECURRENCE-ID"
        ) {
            ensure!(unique.insert(&p.name), "Duplicate {}", p.name);
        }
    }
    ensure!(find("EXRULE").is_none(), "EXRULE is unsupported");
    let start = find("DTSTART").context("Missing DTSTART")?;
    let (from, zone, all_day) = start.parse_time(start.value)?;
    let end = if let Some(end) = find("DTEND") {
        ensure!(find("DURATION").is_none(), "Specify DTEND or DURATION only");
        let (t, z, d) = end.parse_time(end.value)?;
        ensure!(
            d == all_day && z == zone,
            "Use matching start and end date types and time zones"
        );
        ensure!(t > from, "DTEND must follow DTSTART");
        t
    } else {
        let length = if let Some(v) = find("DURATION") {
            duration(v.value, all_day)?
        } else if all_day {
            Duration::days(1)
        } else {
            Duration::zero()
        };
        from.checked_add_signed(length)
            .context("Event ends out of range")?
    };
    ensure!(end.year() <= 9998, "Event end out of range");
    let mut rule = if let Some(p) = find("RRULE") {
        parse_rule(p.value)?
    } else {
        Rule::default()
    };
    rule.clamp = value("X-FREESHOW-CLAMP").eq_ignore_ascii_case("TRUE");
    let uid = unescape(value("UID").trim())?;
    let mut series = Series {
        original: None,
        uid: if uid.is_empty() { crate::id() } else { uid },
        zone,
        start: Stamp(from),
        end: Stamp(end),
        rule,
        cap: None,
        excluded: Default::default(),
        extra: Default::default(),
    };
    if series.rule.count.is_none() {
        series.check_unbounded(budget)?;
    }
    if let Some(n) = series.rule.count {
        series.cap = Some(series.count_end(n, budget)?);
    } else if let Some(until) = &series.rule.until {
        let p = Prop {
            name: String::new(),
            value: until,
            date: None,
            zone: None,
        };
        let (limit, z, day) = p.parse_time(until)?;
        ensure!(all_day == day, "UNTIL must match DTSTART type");
        ensure!(
            day || (zone == Zone::Floating) == (z == Zone::Floating),
            "UNTIL must use UTC for zoned events and local time for floating events"
        );
        let cap = if z == Zone::Utc {
            zone.from_utc(limit)
        } else {
            limit
        };
        ensure!(cap >= from, "UNTIL precedes DTSTART");
        series.cap = Some(Stamp(cap));
    }
    for p in props
        .iter()
        .filter(|p| p.name == "EXDATE" || p.name == "RDATE")
    {
        for raw in p.value.split(',') {
            let (t, z, d) = p.parse_time(raw)?;
            ensure!(d == all_day, "Recurrence date type mismatch");
            let stamp = Stamp(if z == zone {
                t
            } else if z == Zone::Utc {
                zone.from_utc(t)
            } else {
                bail!("Mismatched recurrence zones")
            });
            if p.name == "EXDATE" {
                series.excluded.insert(stamp);
            } else {
                series.extra.insert(stamp);
            }
        }
    }
    series.extra.retain(|s| !series.excluded.contains(s));
    series.validate()?;
    let name = unescape(value("SUMMARY"))?;
    let mut event = Event {
        id: crate::id(),
        name: if name.is_empty() {
            "Untitled event".into()
        } else {
            name
        },
        from: if all_day { from } else { zone.local(from)? },
        to: if all_day {
            end - Duration::seconds(1)
        } else {
            zone.local(end)?
        },
        all_day,
        location: unescape(value("LOCATION"))?,
        notes: unescape(value("DESCRIPTION"))?,
        color: crate::show::color(value("COLOR"), 0x418ff5),
        frequency: series.rule.freq,
        interval: series.rule.interval,
        count: series.rule.count,
        until: None,
        action: Trigger::Notice,
        source: Some(Arc::new(series)),
    };
    // An instant can have a shorter local interval when clocks fall back.
    if event.to < event.from {
        bail!("Event spans an ambiguous local clock change");
    }
    if event.name.trim().is_empty() {
        event.name = "Untitled event".into();
    }
    event.valid()?;
    Ok(Some(event))
}

pub fn decode(bytes: &[u8]) -> Result<Vec<Event>> {
    ensure!(bytes.len() <= MAX_BYTES, "Calendar exceeds 8 MiB");
    // Unfold in bytes first, as an exporter may wrap inside a UTF-8 sequence.
    let mut lines: Vec<Vec<u8>> = vec![];
    for raw in bytes
        .strip_prefix(&[0xef, 0xbb, 0xbf])
        .unwrap_or(bytes)
        .split(|&b| b == b'\n')
    {
        let raw = raw.strip_suffix(b"\r").unwrap_or(raw);
        ensure!(
            !raw.contains(&0) && !raw.contains(&b'\r'),
            "Invalid calendar text"
        );
        if raw.starts_with(b" ") || raw.starts_with(b"\t") {
            lines
                .last_mut()
                .context("Orphan folded line")?
                .extend_from_slice(&raw[1..]);
        } else if !raw.is_empty() {
            ensure!(lines.len() < 200000, "Too many calendar properties");
            lines.push(raw.to_vec());
        }
    }
    let mut stack = Vec::<String>::new();
    let mut events = vec![];
    let mut props = vec![];
    let mut parents = std::collections::HashMap::new();
    let mut detached = Vec::new();
    let mut calendar = false;
    let mut budget = 250000usize;
    for (i, raw) in lines.iter().enumerate() {
        ensure!(raw.len() <= 1024 * 1024, "Calendar line exceeds 1 MiB");
        let line = std::str::from_utf8(raw).context("Calendar must be UTF-8")?;
        let p = Prop::parse(line)
            .with_context(|| format!("Invalid calendar property on line {}", i + 1))?;
        match p.name.as_str() {
            "BEGIN" => {
                let name = p.value.to_ascii_uppercase();
                if stack.is_empty() {
                    ensure!(name == "VCALENDAR" && !calendar, "Expected one VCALENDAR");
                    calendar = true;
                }
                if name == "VEVENT" {
                    ensure!(stack.len() == 1, "Invalid nested event");
                    props.clear();
                }
                ensure!(stack.len() < 16, "Too many nested components");
                stack.push(name);
            }
            "END" => {
                let name = stack.pop().context("Unmatched calendar terminator")?;
                ensure!(name.eq_ignore_ascii_case(p.value), "Incorrect END marker");
                if name == "VEVENT" {
                    let result = parse_one(&props, &mut budget)
                        .map_err(|e| anyhow::anyhow!("Event ending on line {} • {e:#}", i + 1))?;
                    ensure!(
                        events.len() + detached.len() < MAX_EVENTS,
                        "Too many calendar events"
                    );
                    if let Some(original) = props.iter().find(|p| p.name == "RECURRENCE-ID") {
                        let mut ids = props.iter().filter(|p| p.name == "UID");
                        let uid =
                            unescape(ids.next().context("Override missing UID")?.value.trim())?;
                        ensure!(
                            !uid.is_empty() && uid.len() <= 1024 && ids.next().is_none(),
                            "Invalid override UID"
                        );
                        ensure!(
                            props.iter().filter(|v| v.name == "RECURRENCE-ID").count() == 1
                                && !props.iter().any(|v| matches!(
                                    v.name.as_str(),
                                    "RRULE" | "EXDATE" | "RDATE" | "EXRULE"
                                )),
                            "Invalid override rules"
                        );
                        detached.push((uid, original.parse_time(original.value)?, result));
                    } else if let Some(event) = result {
                        let uid = event.source.as_ref().unwrap().uid.clone();
                        ensure!(
                            parents.insert(uid, events.len()).is_none(),
                            "Duplicate calendar UID"
                        );
                        events.push(event);
                    }
                }
            }
            _ if stack.is_empty() => bail!("Unexpected content outside VCALENDAR"),
            _ if stack.len() == 2 && stack[1] == "VEVENT" => props.push(p),
            _ if stack.len() == 1 && p.name == "VERSION" => {
                ensure!(p.value == "2.0", "Expected iCalendar version 2.0")
            }
            _ => {} // No VALARM, attachment, link, or application action is evaluated.
        }
    }
    ensure!(stack.is_empty() && calendar, "Incomplete VCALENDAR");
    // A complete file may place an override before its master. First remove
    // its original occurrence, then add the replacement as a notice-only
    // event. A cancelled override can have no DTSTART or DTEND.
    let mut seen = std::collections::BTreeSet::new();
    for (uid, (time, zone, day), replacement) in detached {
        let index = *parents
            .get(&uid)
            .context("Missing parent event for recurrence override")?;
        let parent = &mut events[index];
        let series = Arc::make_mut(parent.source.as_mut().unwrap());
        ensure!(parent.all_day == day, "Recurrence date type mismatch");
        let stamp = Stamp(if zone == series.zone {
            time
        } else if zone == Zone::Utc && series.zone != Zone::Floating {
            series.zone.from_utc(time)
        } else {
            bail!("Recurrence override zone mismatch")
        });
        ensure!(seen.insert((index, stamp)), "Duplicate recurrence override");
        ensure!(
            series.has_slot(stamp),
            "Override does not match an occurrence"
        );
        series.excluded.insert(stamp);
        series.extra.remove(&stamp);
        series.validate()?;
        if let Some(mut event) = replacement {
            ensure!(event.all_day == day, "Replacement date type mismatch");
            Arc::make_mut(event.source.as_mut().unwrap()).original = Some((stamp, series.zone));
            event.valid()?;
            events.push(event);
        }
    }
    ensure!(!events.is_empty(), "No active events in calendar");
    Ok(events)
}

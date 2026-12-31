use super::super::model::{Event, Frequency, Wall, date};
use super::recurrence::*;
use anyhow::{Result, ensure};
use chrono::{Datelike, Duration, Utc};

fn escaped(value: &str) -> String {
    let mut out = String::new();
    for c in value.replace("\r\n", "\n").chars() {
        match c {
            '\r' | '\n' => out.push_str("\\n"),
            '\\' | ';' | ',' => {
                out.push('\\');
                out.push(c);
            }
            c if c.is_control() && c != '\t' => {}
            _ => out.push(c),
        }
    }
    out
}
fn line(out: &mut String, s: &str) {
    let mut width = 0usize;
    for c in s.chars() {
        if matches!(c, '\r' | '\n') {
            continue;
        }
        if width + c.len_utf8() > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += c.len_utf8();
    }
    out.push_str("\r\n");
}
fn stamp(t: Wall, all_day: bool, zone: Zone) -> String {
    t.format(if all_day {
        "%Y%m%d"
    } else if zone == Zone::Utc {
        "%Y%m%dT%H%M%SZ"
    } else {
        "%Y%m%dT%H%M%S"
    })
    .to_string()
}
fn date_line(
    out: &mut String,
    name: &str,
    all_day: bool,
    zone: Zone,
    values: impl Iterator<Item = Wall>,
) {
    let mut key = name.to_owned();
    if all_day {
        key.push_str(";VALUE=DATE");
    } else if let Zone::Named(tz) = zone {
        key.push_str(";TZID=");
        key.push_str(tz.name());
    }
    let values = values.map(|t| stamp(t, all_day, zone)).collect::<Vec<_>>();
    if !values.is_empty() {
        line(out, &format!("{key}:{}", values.join(",")));
    }
}
fn native_rule(e: &Event) -> Result<Rule> {
    let mut r = Rule {
        freq: e.frequency,
        count: e.count,
        interval: e.interval,
        ..Default::default()
    };
    if let Some(limit) = &e.until {
        let limit = date(limit)?.and_hms_opt(23, 59, 59).unwrap();
        let last = e.last_before(limit).unwrap_or(limit);
        r.count = None;
        r.until = Some(stamp(last, e.all_day, Zone::Floating));
    }
    if matches!(e.frequency, Frequency::WeekOfMonth | Frequency::LastWeekday) {
        r.freq = Frequency::Monthly;
        let n = if e.frequency == Frequency::LastWeekday {
            -1
        } else {
            (1 + e.from.day0() / 7) as i8
        };
        r.weekdays
            .push((n, e.from.weekday().num_days_from_monday() as u8));
        r.clamp = n == 5;
    } else if e.frequency == Frequency::Monthly || e.frequency == Frequency::Yearly {
        r.clamp = true;
    }
    Ok(r)
}
fn rule_line(out: &mut String, rule: &Rule) {
    let name = match rule.freq {
        Frequency::Once => return,
        Frequency::Daily => "DAILY",
        Frequency::Weekly => "WEEKLY",
        Frequency::Yearly => "YEARLY",
        _ => "MONTHLY",
    };
    let mut parts = vec![format!("FREQ={name}")];
    if rule.interval != 1 {
        parts.push(format!("INTERVAL={}", rule.interval));
    }
    if let Some(count) = rule.count {
        parts.push(format!("COUNT={count}"));
    }
    if let Some(until) = &rule.until {
        parts.push(format!("UNTIL={until}"));
    }
    if rule.wkst != 0 {
        parts.push(format!("WKST={}", DAYS[rule.wkst as usize]));
    }
    if !rule.weekdays.is_empty() {
        let days = rule
            .weekdays
            .iter()
            .map(|&(n, d)| {
                let day = DAYS[d as usize];
                if n == 0 {
                    day.to_owned()
                } else {
                    format!("{n}{day}")
                }
            })
            .collect::<Vec<_>>()
            .join(",");
        parts.push(format!("BYDAY={days}"));
    }
    if !rule.monthdays.is_empty() {
        parts.push(format!(
            "BYMONTHDAY={}",
            rule.monthdays
                .iter()
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join(",")
        ));
    }
    if !rule.months.is_empty() {
        parts.push(format!(
            "BYMONTH={}",
            rule.months
                .iter()
                .map(|n| n.to_string())
                .collect::<Vec<_>>()
                .join(",")
        ));
    }
    line(out, &format!("RRULE:{}", parts.join(";")));
    if rule.clamp {
        line(out, "X-FREESHOW-CLAMP:TRUE");
    }
}
pub fn uid(e: &Event) -> String {
    e.source
        .as_ref()
        .map(|s| s.uid.clone())
        .unwrap_or_else(|| format!("{}@freeshow-gpui", e.id))
}
pub fn encode(events: &[Event]) -> Result<Vec<u8>> {
    ensure!(!events.is_empty(), "No events to export");
    let mut out = String::new();
    for header in [
        "BEGIN:VCALENDAR",
        "VERSION:2.0",
        "PRODID:-//FreeShow GPUI//Calendar//EN",
        "CALSCALE:GREGORIAN",
    ] {
        line(&mut out, header);
    }
    let updated = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    let parents = events
        .iter()
        .filter_map(|e| e.source.as_deref())
        .filter(|s| s.original.is_none())
        .map(|s| s.uid.as_str())
        .collect::<std::collections::HashSet<_>>();
    let mut replacements =
        std::collections::BTreeMap::<&str, std::collections::BTreeSet<Stamp>>::new();
    for s in events.iter().filter_map(|e| e.source.as_deref()) {
        if let Some((stamp, _)) = s.original {
            replacements.entry(&s.uid).or_default().insert(stamp);
        }
    }
    for e in events {
        e.valid()?;
        let (start, end, zone) = if let Some(source) = &e.source {
            (source.start.0, source.end.0, source.zone)
        } else {
            (
                e.from,
                if e.all_day {
                    e.to + Duration::seconds(1)
                } else {
                    e.to
                },
                Zone::Floating,
            )
        };
        line(&mut out, "BEGIN:VEVENT");
        // If a local edit has detached the master from the subscription,
        // export the surviving replacement as a standalone event.
        let standalone = e
            .source
            .as_deref()
            .is_some_and(|s| s.original.is_some() && !parents.contains(s.uid.as_str()));
        let key = if standalone {
            format!("{}@freeshow-gpui", e.id)
        } else {
            uid(e)
        };
        line(&mut out, &format!("UID:{}", escaped(&key)));
        line(&mut out, &format!("DTSTAMP:{updated}"));
        date_line(&mut out, "DTSTART", e.all_day, zone, std::iter::once(start));
        if end > start {
            date_line(&mut out, "DTEND", e.all_day, zone, std::iter::once(end));
        }
        for (name, text) in [
            ("SUMMARY", &e.name),
            ("LOCATION", &e.location),
            ("DESCRIPTION", &e.notes),
        ] {
            if !text.is_empty() {
                line(&mut out, &format!("{name}:{}", escaped(text)));
            }
        }
        line(&mut out, &format!("COLOR:#{:06x}", e.color));
        if let Some(s) = &e.source {
            if let Some((stamp, zone)) = s.original
                && !standalone
            {
                date_line(
                    &mut out,
                    "RECURRENCE-ID",
                    e.all_day,
                    zone,
                    std::iter::once(stamp.0),
                );
            }
            rule_line(&mut out, &s.rule);
            let moved = replacements.get(s.uid.as_str());
            date_line(
                &mut out,
                "EXDATE",
                e.all_day,
                zone,
                s.excluded
                    .iter()
                    .filter(|t| moved.is_none_or(|m| !m.contains(*t)))
                    .map(|s| s.0),
            );
            date_line(
                &mut out,
                "RDATE",
                e.all_day,
                zone,
                s.extra.iter().map(|s| s.0),
            );
        } else {
            rule_line(&mut out, &native_rule(e)?);
        }
        line(&mut out, "END:VEVENT");
    }
    line(&mut out, "END:VCALENDAR");
    Ok(out.into_bytes())
}

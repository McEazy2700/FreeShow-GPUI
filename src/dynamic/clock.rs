use super::*;
pub(crate) fn duration(seconds: u64) -> String {
    if seconds >= 3600 {
        format!(
            "{:02}:{:02}:{:02}",
            seconds / 3600,
            seconds / 60 % 60,
            seconds % 60
        )
    } else {
        format!("{:02}:{:02}", seconds / 60, seconds % 60)
    }
}

pub(super) fn calendar(key: &str, now: DateTime<Local>, offset: isize) -> Option<String> {
    use chrono::{Datelike, Duration, Months, Timelike};
    let n = offset.clamp(-10_000, 10_000) as i64;
    let local = now.naive_local();
    match key {
        "time_date" | "time_str_day" => {
            // Offset the calendar date, not the elapsed number of seconds.
            // A Sunday crossing a daylight change may be 23 or 25 hours.
            let date = local.date().checked_add_signed(Duration::days(n))?;
            Some(if key == "time_date" {
                format!("{:02}", date.day())
            } else {
                calendar::label(date, false)
            })
        }
        "time_year" | "time_month" | "time_str_month" => {
            // Date.setMonth/FullYear carry any excess days into the next
            // month. E.g. January 31 + one month is in March.
            let months =
                Months::new(n.unsigned_abs() as u32 * if key == "time_year" { 12 } else { 1 });
            let first = local.date().with_day(1)?;
            let month = if n < 0 {
                first.checked_sub_months(months)
            } else {
                first.checked_add_months(months)
            }?;
            let date = month.checked_add_signed(Duration::days(local.day0().into()))?;
            Some(match key {
                "time_year" => date.year().to_string(),
                "time_month" => format!("{:02}", date.month()),
                _ => calendar::label(date, true),
            })
        }
        "time_hours" => Some(format!(
            "{:02}",
            local.checked_add_signed(Duration::hours(n))?.hour()
        )),
        "time_minutes" => Some(format!(
            "{:02}",
            local.checked_add_signed(Duration::minutes(n))?.minute()
        )),
        "time_seconds" => Some(format!(
            "{:02}",
            local.checked_add_signed(Duration::seconds(n))?.second()
        )),
        _ => None,
    }
}

pub(super) fn parse(clock: &str) -> Option<chrono::NaiveTime> {
    chrono::NaiveTime::parse_from_str(clock, "%H:%M:%S")
        .or_else(|_| chrono::NaiveTime::parse_from_str(clock, "%H:%M"))
        .ok()
}

pub(super) fn until(clock: &str, now: DateTime<Local>) -> Option<i64> {
    Some((parse(clock)? - now.time()).num_seconds())
}
pub(super) fn timer_field(part: &str, secs: i64, over: bool) -> String {
    let magnitude = secs.unsigned_abs();
    let sign = if over || secs < 0 { "-" } else { "" };
    match part {
        "seconds" => format!("{sign}{magnitude}"),
        "m" | "mp" | "s" | "sp" => {
            let minute = part.starts_with('m');
            let value = match (minute, over) {
                (true, true) => 0,
                (true, false) => magnitude / 60,
                (false, true) => magnitude,
                (false, false) => magnitude % 60,
            };
            let prefix = if over && !minute && secs >= 0 {
                "-"
            } else {
                ""
            };
            let width = if part.ends_with('p') { 2 } else { 1 };
            format!("{prefix}{value:0width$}")
        }
        _ if magnitude >= 86_400 => format!(
            "{sign}{}, {}",
            magnitude / 86_400,
            duration(magnitude % 86_400)
        ),
        _ => format!("{sign}{}", duration(magnitude)),
    }
}
fn timer_parts(name: &str) -> (&str, &str) {
    name.split_once('_')
        .filter(|(p, _)| matches!(*p, "seconds" | "m" | "mp" | "s" | "sp"))
        .unwrap_or(("", name))
}

fn saved<'a>(r: &'a Resolver<'_>, id: &str) -> Option<&'a V> {
    r.source.metadata.as_ref()?["manifest"]["timers"]
        .as_object()?
        .values()
        .find(|v| normalized(string(&v["name"])) == id)
}

pub(super) fn exact_timer(r: &Resolver<'_>, name: &str) -> bool {
    let (_, id) = timer_parts(name);
    r.desk
        .is_some_and(|d| d.planner.timer_choices().any(|(_, n)| normalized(n) == id))
        || saved(r, id).is_some()
}

pub(super) fn timer(r: &Resolver<'_>, token: &Token<'_>) -> String {
    let (part, id) = timer_parts(&token.key[6..]);
    let live = r.desk.and_then(|d| {
        let (key, _) = d
            .planner
            .timer_choices()
            .find(|(_, n)| normalized(n) == id)?;
        d.planner.dynamic_timer(key)
    });
    let imported = || {
        let t = saved(r, id)?;
        let seconds = if t["type"] == "clock" {
            until(string(&t["time"]), r.now)?
        } else {
            t["value"].as_i64().or_else(|| t["start"].as_i64())?
        };
        if t["overflow"] == true {
            let start = t["start"].as_i64().unwrap_or(0);
            let end = t["end"].as_i64().unwrap_or(0);
            Some((
                seconds,
                seconds < 0
                    || t["type"] == "counter"
                        && if start < end {
                            seconds > end
                        } else {
                            seconds < end
                        },
            ))
        } else {
            Some((seconds.max(0), false))
        }
    };
    match live.or_else(imported) {
        Some((sec, over)) => timer_field(part, sec, over),
        None if token.fallback.is_some() => String::new(),
        None => timer_field(part, 0, false),
    }
}

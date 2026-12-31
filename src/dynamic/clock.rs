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
    use chrono::{Duration, Months};
    let n = offset as i64;
    let (t, format) = match key {
        "time_date" => (now + Duration::days(n), "%d"),
        "time_str_day" => (now + Duration::days(n), "%A"),
        "time_year" | "time_month" | "time_str_month" => {
            let months =
                Months::new(n.unsigned_abs() as u32 * if key == "time_year" { 12 } else { 1 });
            let t = if n < 0 {
                now.checked_sub_months(months)
            } else {
                now.checked_add_months(months)
            }?;
            (
                t,
                if key == "time_year" {
                    "%Y"
                } else if key == "time_str_month" {
                    "%B"
                } else {
                    "%m"
                },
            )
        }
        "time_hours" => (now + Duration::hours(n), "%H"),
        "time_minutes" => (now + Duration::minutes(n), "%M"),
        "time_seconds" => (now + Duration::seconds(n), "%S"),
        _ => return None,
    };
    Some(t.format(format).to_string())
}

pub(super) fn until(clock: &str, now: DateTime<Local>) -> Option<i64> {
    let time = chrono::NaiveTime::parse_from_str(clock, "%H:%M:%S")
        .or_else(|_| chrono::NaiveTime::parse_from_str(clock, "%H:%M"))
        .ok()?;
    Some((time - now.time()).num_seconds())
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
        _ => format!("{sign}{}", duration(magnitude)),
    }
}
pub(super) fn timer(r: &Resolver<'_>, token: &Token<'_>) -> String {
    let name = &token.key[6..];
    let (part, id) = name
        .split_once('_')
        .filter(|(p, _)| matches!(*p, "seconds" | "m" | "mp" | "s" | "sp"))
        .unwrap_or(("", name));
    let live = r.desk.and_then(|d| {
        let (key, _) = d
            .planner
            .timer_choices()
            .find(|(_, n)| normalized(n) == id)?;
        d.planner.dynamic_timer(key)
    });
    let imported = || {
        let timers = r.source.metadata.as_ref()?["manifest"]["timers"].as_object()?;
        let t = timers
            .values()
            .find(|v| normalized(string(&v["name"])) == id)?;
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

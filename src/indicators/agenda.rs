use super::{Face, Frame, V, string};
use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Duration, Local, NaiveDate, NaiveDateTime as Wall, NaiveTime};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct EventRow {
    pub at: Wall,
    pub time: String,
    pub name: String,
    pub location: String,
    pub notes: String,
}
impl EventRow {
    pub(crate) fn new(at: Wall, timed: bool, name: &str, location: &str, notes: &str) -> Self {
        let clip = |s: &str, n| s.chars().take(n).collect::<String>();
        Self {
            at,
            time: if timed {
                at.format(crate::welcome::clock::pattern(false)).to_string()
            } else {
                String::new()
            },
            name: clip(name, 180),
            location: clip(location, 180),
            notes: clip(notes, 512),
        }
    }
    pub(super) fn title(&self) -> String {
        if self.location.is_empty() {
            self.name.clone()
        } else {
            format!("{} – {}", self.name, self.location)
        }
    }
    pub(super) fn summary(&self) -> String {
        let mut line = self.title();
        if !self.time.is_empty() {
            line = format!("{} {line}", self.time);
        }
        if !self.notes.is_empty() {
            line.push_str("\n    ");
            line.push_str(&self.notes);
        }
        line
    }
}
#[derive(Debug, Clone, Copy)]
pub(crate) struct Window {
    pub from: Wall,
    pub until: Option<Wall>,
    pub limit: usize,
}
pub(super) fn time(s: &str) -> Result<NaiveTime> {
    if s.trim().is_empty() {
        return Ok(NaiveTime::MIN);
    }
    NaiveTime::parse_from_str(s.trim(), "%H:%M")
        .or_else(|_| NaiveTime::parse_from_str(s.trim(), "%H:%M:%S"))
        .context("Use HH:MM for time")
}
pub(super) fn number(v: &V, default: i64) -> i64 {
    v.as_i64()
        .or_else(|| string(v).parse().ok())
        .unwrap_or(default)
}
impl Window {
    pub(super) fn read(v: &V, now: Wall) -> Result<Self> {
        let days = number(&v["startDaysFromToday"], 0);
        ensure!(days.unsigned_abs() <= 36500, "Date offset too large");
        let start = if v["enableStartDate"] == true {
            let date = NaiveDate::parse_from_str(string(&v["startDate"]), "%Y-%m-%d")
                .context("Use YYYY-MM-DD for the date")?;
            date.and_time(time(string(&v["startTime"]))?)
        } else if days == 0 {
            now
        } else {
            now.date()
                .checked_add_signed(Duration::days(days))
                .context("Date out of range")?
                .and_time(NaiveTime::MIN)
        };
        let (from, until) = if v["justOneDay"] == true {
            let from = start.date().and_time(time(string(&v["fromTime"]))?);
            let mut to = start.date().and_time(time(string(&v["toTime"]))?);
            if to <= from {
                to = to
                    .checked_add_signed(Duration::days(1))
                    .context("Date out of range")?;
            }
            (from, Some(to))
        } else {
            (start, None)
        };
        let count = number(&v["maxEvents"], 5);
        ensure!(count >= 0, "Choose at least zero events");
        Ok(Self {
            from,
            until,
            limit: if count == 0 {
                128
            } else {
                count.min(128) as usize
            },
        })
    }
    pub(crate) fn accepts(&self, start: Wall, end: Wall) -> bool {
        end >= self.from && self.until.is_none_or(|to| start <= to)
    }
}
fn wall(v: &V) -> Option<Wall> {
    if let Some(ms) = v.as_i64() {
        return Some(
            DateTime::from_timestamp_millis(ms)?
                .with_timezone(&Local)
                .naive_local(),
        );
    }
    let s = string(v);
    DateTime::parse_from_rfc3339(s)
        .map(|dt| dt.with_timezone(&Local).naive_local())
        .ok()
        .or_else(|| s.parse().ok())
        .or_else(|| {
            NaiveDate::parse_from_str(s, "%Y-%m-%d")
                .ok()
                .map(|d| d.and_time(NaiveTime::MIN))
        })
}
pub(super) fn resolve(v: &V, f: &Frame<'_>) -> (Face, String) {
    let Ok(window) = Window::read(v, f.now.naive_local()) else {
        return (Face::Agenda(vec![]), String::new());
    };
    let mut rows = f
        .desk
        .map(|d| d.planner.indicator_events(window))
        .unwrap_or_default();
    if let Some(events) = f.manifest["events"].as_object() {
        for e in events.values().take(10000).filter(|e| e["type"] == "event") {
            let Some(start) = wall(&e["from"]) else {
                continue;
            };
            let name = string(&e["name"]);
            if name.is_empty() || !window.accepts(start, wall(&e["to"]).unwrap_or(start)) {
                continue;
            }
            rows.push(EventRow::new(
                start,
                e["time"] == true,
                name,
                string(&e["location"]),
                string(&e["notes"]),
            ));
        }
    }
    rows.sort_by(|a, b| a.at.cmp(&b.at).then(a.name.cmp(&b.name)));
    rows.dedup();
    rows.truncate(window.limit);
    let summary = rows
        .iter()
        .map(EventRow::summary)
        .collect::<Vec<_>>()
        .join("\n");
    (Face::Agenda(rows), summary)
}

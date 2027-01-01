//! The two time domains deliberately stay separate. Counters measure elapsed
//! monotonic time. Event and clock targets follow the local wall clock.
use anyhow::{Context, Result, ensure};
use chrono::{
    Datelike, Days, Local, Months, NaiveDate, NaiveDateTime, NaiveTime, TimeZone, Timelike,
};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, time::Duration};

pub type Wall = NaiveDateTime;
pub fn now() -> Wall {
    Local::now().naive_local().with_nanosecond(0).unwrap()
}
pub fn date(value: &str) -> Result<NaiveDate> {
    let day = NaiveDate::parse_from_str(value.trim(), "%Y-%m-%d")
        .context("Enter a date as YYYY-MM-DD")?;
    ensure!(
        (1..=9998).contains(&day.year()),
        "Year must be between 0001 and 9998"
    );
    Ok(day)
}
pub fn time(value: &str) -> Result<NaiveTime> {
    let time = NaiveTime::parse_from_str(value.trim(), "%H:%M:%S")
        .or_else(|_| NaiveTime::parse_from_str(value.trim(), "%H:%M"))
        .context("Enter a 24-hour time as HH:MM or HH:MM:SS")?;
    ensure!(time.nanosecond() == 0, "Use whole seconds");
    Ok(time)
}
pub fn seconds(value: &str) -> Result<i64> {
    let parts = value
        .trim()
        .split(':')
        .map(|s| s.parse::<u32>())
        .collect::<Result<Vec<_>, _>>()
        .context("Enter seconds, MM:SS, or HH:MM:SS")?;
    let mut total = 0i64;
    ensure!(
        (1..=3).contains(&parts.len()),
        "Enter seconds, MM:SS, or HH:MM:SS"
    );
    for (i, n) in parts.iter().enumerate() {
        ensure!(
            i == 0 || *n < 60,
            "Minute and second fields must be below 60"
        );
        total = total * 60 + i64::from(*n);
    }
    ensure!(total <= 315_360_000, "Maximum timer duration is ten years");
    Ok(total)
}
pub fn label(seconds: i64, hours: bool) -> String {
    let value = seconds.unsigned_abs();
    let sign = if seconds < 0 { "−" } else { "" };
    if hours && value >= 3600 {
        format!(
            "{sign}{:02}:{:02}:{:02}",
            value / 3600,
            value / 60 % 60,
            value % 60
        )
    } else {
        format!("{sign}{:02}:{:02}", value / 60, value % 60)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Counter,
    Clock(String),
    Event(String),
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TimerSpec {
    pub id: String,
    pub name: String,
    pub target: Target,
    pub start: i64,
    pub end: i64,
    pub hours: bool,
    pub overflow: bool,
    pub warn: Option<i64>,
    // A disabled warning can be configured before the operator enables it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inactive_warn: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub warn_color: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overflow_color: Option<u32>,
    pub flash: bool,
    pub bar: bool,
}
impl Default for TimerSpec {
    fn default() -> Self {
        Self {
            id: "default".into(),
            name: "05:00".into(),
            target: Target::Counter,
            start: 300,
            end: 0,
            hours: true,
            overflow: false,
            warn: None,
            inactive_warn: None,
            warn_color: None,
            overflow_color: None,
            flash: false,
            bar: false,
        }
    }
}
#[derive(Debug, Clone, Copy, Default)]
pub struct Run {
    elapsed: Duration,
    since: Option<Duration>,
}
impl Run {
    pub(super) fn seek_elapsed(&mut self, elapsed: Duration, now: Duration) {
        self.elapsed = elapsed;
        self.since = self.since.map(|_| now);
    }
    pub fn play(&mut self, now: Duration) {
        self.since.get_or_insert(now);
    }
    pub fn pause(&mut self, now: Duration) {
        self.elapsed = self.elapsed_at(now);
        self.since = None;
    }
    pub fn elapsed_at(&self, now: Duration) -> Duration {
        self.elapsed.saturating_add(
            self.since
                .map_or(Duration::ZERO, |start| now.saturating_sub(start)),
        )
    }
    pub fn running(&self) -> bool {
        self.since.is_some()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct LiveTimer {
    pub id: String,
    pub label: String,
    pub color: u32,
    pub progress: Option<f32>,
}
#[derive(Clone, Copy)]
pub struct Tick {
    pub wall: Wall,
    pub elapsed: Duration,
}
pub(super) fn timer_color(value: &str) -> Option<u32> {
    let hex = value.strip_prefix('#')?;
    (hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| u32::from_str_radix(hex, 16).ok())
        .flatten()
}
impl TimerSpec {
    pub(super) fn set_warning(&mut self, enabled: bool) {
        let offset = self.warning_offset();
        self.warn = enabled.then_some(offset);
        self.inactive_warn = (!enabled).then_some(offset);
    }
    pub(super) fn warning_offset(&self) -> i64 {
        self.warn.or(self.inactive_warn).unwrap_or(30)
    }
    pub fn total(&self) -> i64 {
        self.start.abs_diff(self.end).min(i64::MAX as u64) as i64
    }
    pub fn finished(&self, run: &Run, tick: Tick) -> bool {
        self.target == Target::Counter
            && !self.overflow
            && run.elapsed_at(tick.elapsed).as_secs() >= self.total() as u64
    }
    pub fn value(&self, run: &Run, tick: Tick, events: &[Event]) -> Option<(i64, i64)> {
        let after = |target: Wall| {
            // Account for local daylight-saving changes over a multi-day countdown.
            let s = match (
                Local.from_local_datetime(&target).earliest(),
                Local.from_local_datetime(&tick.wall).earliest(),
            ) {
                (Some(deadline), Some(now)) => (deadline - now).num_seconds(),
                _ => (target - tick.wall).num_seconds(),
            };
            (if self.overflow { s } else { s.max(0) }, s)
        };
        match &self.target {
            Target::Counter => {
                let elapsed = run.elapsed_at(tick.elapsed).as_secs().min(i64::MAX as u64) as i64;
                let left = self.total() - elapsed;
                let shown = if self.overflow {
                    elapsed
                } else {
                    elapsed.min(self.total())
                };
                Some((
                    if self.start < self.end {
                        self.start.saturating_add(shown)
                    } else {
                        self.start.saturating_sub(shown)
                    },
                    left,
                ))
            }
            Target::Clock(t) => Some(after(tick.wall.date().and_time(time(t).ok()?))),
            Target::Event(id) => {
                let event = events.iter().find(|e| e.id == *id)?;
                // Keep the last occurrence visible for one hour, like FreeShow.
                let from = tick.wall.checked_sub_signed(chrono::Duration::hours(1))?;
                let next = event.next(from).or_else(|| event.last_before(tick.wall))?;
                Some(after(next))
            }
        }
    }
    pub fn display(&self, run: &Run, tick: Tick, events: &[Event]) -> LiveTimer {
        let mut live = LiveTimer {
            id: self.id.clone(),
            label: "—".into(),
            color: 0xffffff,
            progress: None,
        };
        if let Some((shown, left)) = self.value(run, tick, events) {
            live.label = label(shown, self.hours);
            let warning = self.warn.is_some_and(|n| left <= n);
            if !self.flash || tick.wall.second().is_multiple_of(2) {
                if left <= 0 {
                    live.color = self.overflow_color.unwrap_or(0xff526f);
                } else if warning {
                    live.color = self.warn_color.unwrap_or(0xffce56);
                }
            }
            if self.bar && self.target == Target::Counter && self.total() > 0 {
                live.progress = Some((left as f32 / self.total() as f32).clamp(0., 1.));
            }
        }
        live
    }
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum Frequency {
    #[default]
    Once,
    Daily,
    Weekly,
    Monthly,
    Yearly,
    WeekOfMonth,
    LastWeekday,
}
impl Frequency {
    pub fn next(self) -> Self {
        match self {
            Self::Once => Self::Daily,
            Self::Daily => Self::Weekly,
            Self::Weekly => Self::Monthly,
            Self::Monthly => Self::Yearly,
            Self::Yearly => Self::WeekOfMonth,
            Self::WeekOfMonth => Self::LastWeekday,
            Self::LastWeekday => Self::Once,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Once => "Once",
            Self::Daily => "Daily",
            Self::Weekly => "Weekly",
            Self::Monthly => "Monthly",
            Self::Yearly => "Yearly",
            Self::WeekOfMonth => "Same weekday each month",
            Self::LastWeekday => "Last matching weekday",
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Trigger {
    Notice,
    Show(String),
    Timer(String),
    Next,
    Previous,
    Clear,
}

pub(super) mod iso {
    use super::Wall;
    use serde::{Deserialize, Deserializer, Serializer};
    pub fn serialize<S: Serializer>(v: &Wall, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&v.format("%Y-%m-%dT%H:%M:%S").to_string())
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Wall, D::Error> {
        Wall::parse_from_str(&String::deserialize(d)?, "%Y-%m-%dT%H:%M:%S")
            .map_err(serde::de::Error::custom)
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Event {
    pub id: String,
    pub name: String,
    #[serde(with = "iso")]
    pub from: Wall,
    #[serde(with = "iso")]
    pub to: Wall,
    pub all_day: bool,
    pub location: String,
    pub notes: String,
    pub color: u32,
    pub frequency: Frequency,
    pub interval: u32,
    pub count: Option<u32>,
    pub until: Option<String>,
    pub action: Trigger,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<std::sync::Arc<super::ical::Series>>,
}
impl Event {
    pub fn valid(&self) -> Result<()> {
        if let Some(source) = &self.source {
            ensure!(
                self.action == Trigger::Notice,
                "Imported events cannot run actions"
            );
            source.validate()?;
        }
        ensure!(!self.name.trim().is_empty(), "Give the event a name");
        ensure!(self.to >= self.from, "End must follow the start");
        ensure!(
            (1..=10000).contains(&self.interval),
            "Repeat interval must be between 1 and 10,000"
        );
        ensure!(self.count != Some(0), "Enter at least one occurrence");
        if let Some(until) = &self.until {
            ensure!(
                date(until)? >= self.from.date(),
                "Repeat end must follow the start"
            );
        }
        Ok(())
    }
    pub fn at(&self, index: u32) -> Option<Wall> {
        if self.count.is_some_and(|max| index >= max) {
            return None;
        }
        let n = self.interval.checked_mul(index)?;
        let start = self.from.date();
        let day = if index == 0 {
            start
        } else {
            match self.frequency {
                Frequency::Once => return None,
                Frequency::Daily => start.checked_add_days(Days::new(n as u64))?,
                Frequency::Weekly => start.checked_add_days(Days::new(n as u64 * 7))?,
                Frequency::Monthly => start.checked_add_months(Months::new(n))?,
                Frequency::Yearly => start.checked_add_months(Months::new(n.checked_mul(12)?))?,
                Frequency::WeekOfMonth | Frequency::LastWeekday => {
                    let first = start.with_day(1)?.checked_add_months(Months::new(n))?;
                    let last = first.checked_add_months(Months::new(1))?.pred_opt()?;
                    let offset = (last.weekday().num_days_from_monday() + 7
                        - start.weekday().num_days_from_monday())
                        % 7;
                    let end = last.checked_sub_days(Days::new(offset as u64))?;
                    if self.frequency == Frequency::LastWeekday {
                        end
                    } else {
                        let offset = (start.weekday().num_days_from_monday() + 7
                            - first.weekday().num_days_from_monday())
                            % 7;
                        first
                            .checked_add_days(Days::new((offset + 7 * (start.day0() / 7)) as u64))?
                            .min(end)
                    }
                }
            }
        };
        if let Some(until) = &self.until
            && day > date(until).ok()?
        {
            return None;
        }
        Some(day.and_time(self.from.time()))
    }
    // Jump directly to the recurrence bucket, even for old daily series.
    // Recompute from the original day so January 31 → February 28 → March 31.
    fn bucket(&self, instant: Wall) -> u32 {
        let days = (instant.date() - self.from.date()).num_days().max(0) as u32;
        let months = (instant.year() - self.from.year()) * 12 + instant.month0() as i32
            - self.from.month0() as i32;
        let count = match self.frequency {
            Frequency::Once => 0,
            Frequency::Daily => days,
            Frequency::Weekly => days / 7,
            Frequency::Yearly => months.max(0) as u32 / 12,
            _ => months.max(0) as u32,
        };
        count / self.interval.max(1)
    }
    pub fn next(&self, from: Wall) -> Option<Wall> {
        if let Some(s) = &self.source {
            return s.nearest(from, true);
        }
        let i = self.bucket(from);
        let t = self.at(i)?;
        if t >= from { Some(t) } else { self.at(i + 1) }
    }
    pub fn last_before(&self, wall: Wall) -> Option<Wall> {
        if let Some(s) = &self.source {
            return s.nearest(wall, false);
        }
        let cap = self
            .until
            .as_ref()
            .and_then(|s| date(s).ok())
            .and_then(|d| d.and_hms_opt(23, 59, 59))
            .unwrap_or(wall)
            .min(wall);
        let i = self
            .bucket(cap)
            .min(self.count.unwrap_or(u32::MAX).saturating_sub(1));
        if let Some(t) = self.at(i)
            && t <= cap
        {
            return Some(t);
        }
        self.at(i.checked_sub(1)?)
    }
    pub fn overlaps(&self, day: NaiveDate) -> Option<Wall> {
        if self.frequency == Frequency::Once
            && self
                .source
                .as_ref()
                .is_none_or(|s| s.extra.is_empty() && s.excluded.is_empty())
        {
            return (self.from.date() <= day
                && self.to.date() >= day
                && (self.from.date() == day || self.to > day.and_hms_opt(0, 0, 0)?))
            .then_some(self.from);
        }
        let last = self.last_before(day.and_hms_opt(23, 59, 59)?)?;
        let end = last.checked_add_signed(self.to - self.from)?;
        (last.date() == day || end > day.and_hms_opt(0, 0, 0)?).then_some(last)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Library {
    pub timers: Vec<TimerSpec>,
    pub events: Vec<Event>,
}
impl Default for Library {
    fn default() -> Self {
        Self {
            timers: vec![TimerSpec::default()],
            events: vec![],
        }
    }
}
impl Library {
    pub fn validate(&self) -> Result<()> {
        let mut ids = std::collections::HashSet::new();
        for id in self
            .timers
            .iter()
            .map(|t| &t.id)
            .chain(self.events.iter().map(|e| &e.id))
        {
            ensure!(
                !id.is_empty() && ids.insert(id),
                "Duplicate or empty calendar ID"
            );
        }
        for event in &self.events {
            event.valid()?;
        }
        for timer in &self.timers {
            ensure!(!timer.name.trim().is_empty(), "Give the timer a name");
            ensure!(
                (0..=315360000).contains(&timer.start) && (0..=315360000).contains(&timer.end),
                "Invalid timer duration"
            );
            if let Target::Clock(t) = &timer.target {
                time(t)?;
            }
        }
        Ok(())
    }
    pub fn save(&self, path: &std::path::Path) -> Result<()> {
        self.validate()?;
        crate::show::save(path, &serde_json::to_vec(self)?)
    }
    pub fn load(path: &std::path::Path) -> Result<Self> {
        let data = match std::fs::read(path) {
            Ok(data) => data,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Self::default()),
            Err(e) => return Err(e.into()),
        };
        let library: Self = serde_json::from_slice(&data)?;
        library.validate()?;
        Ok(library)
    }
}

pub struct Scheduler {
    checked: Wall,
    played: HashMap<String, Wall>,
    pub paused: bool,
}
impl Scheduler {
    pub fn new(wall: Wall) -> Self {
        Self {
            checked: wall,
            played: HashMap::new(),
            paused: false,
        }
    }
    pub fn due(&mut self, events: &[Event], wall: Wall) -> Vec<(String, Trigger)> {
        let previous = std::mem::replace(&mut self.checked, wall);
        if wall <= previous || self.paused {
            return vec![];
        }
        // Never replay a backlog of live actions on wake from sleep.
        let from = previous
            .checked_add_signed(chrono::Duration::seconds(1))
            .unwrap_or(wall)
            .max(
                wall.checked_sub_signed(chrono::Duration::seconds(3))
                    .unwrap_or(wall),
            );
        let mut result = vec![];
        for e in events {
            if e.source.is_some() {
                continue;
            }
            if let Some(at) = e.next(from)
                && at <= wall
                && !self.played.get(&e.id).is_some_and(|seen| *seen >= at)
            {
                self.played.insert(e.id.clone(), at);
                result.push((at, e.name.clone(), e.action.clone()));
            }
        }
        result.sort_by_key(|(t, _, _)| *t);
        result
            .into_iter()
            .map(|(_, name, action)| (name, action))
            .collect()
    }
}

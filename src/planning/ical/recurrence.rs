//! RFC 5545 dates stay in the original time zone throughout recurrence
//! evaluation. Converting only DTSTART loses the event's hour at DST changes.
use super::super::model::{Frequency, Wall, iso};
use anyhow::{Context, Result, bail, ensure};
use chrono::{Datelike, Days, Local, LocalResult, Months, NaiveDate, TimeZone, Utc};
use chrono_tz::Tz;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

pub const DAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];

#[derive(Debug, Clone, Copy, Hash, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Stamp(#[serde(with = "iso")] pub Wall);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Zone {
    #[default]
    Floating,
    Utc,
    Named(Tz),
}
impl From<Zone> for String {
    fn from(zone: Zone) -> Self {
        match zone {
            Zone::Floating => String::new(),
            Zone::Utc => "UTC".into(),
            Zone::Named(tz) => tz.name().to_owned(),
        }
    }
}
impl TryFrom<String> for Zone {
    type Error = anyhow::Error;
    fn try_from(value: String) -> Result<Self> {
        Ok(match value.as_str() {
            "" => Self::Floating,
            "UTC" | "Etc/UTC" => Self::Utc,
            _ => Self::Named(
                value
                    .parse()
                    .with_context(|| format!("Unknown time zone {value}"))?,
            ),
        })
    }
}
fn unambiguous<T>(result: LocalResult<T>, t: Wall) -> Result<T> {
    match result {
        LocalResult::Single(v) => Ok(v),
        LocalResult::Ambiguous(_, _) => bail!("Ambiguous local time {t}. Use a UTC timestamp"),
        LocalResult::None => bail!("Nonexistent local time {t}. Check daylight saving time"),
    }
}
impl Zone {
    pub fn local(self, t: Wall) -> Result<Wall> {
        match self {
            Self::Floating => {
                unambiguous(Local.from_local_datetime(&t), t)?;
                Ok(t)
            }
            Self::Utc => Ok(Utc
                .from_utc_datetime(&t)
                .with_timezone(&Local)
                .naive_local()),
            Self::Named(tz) => Ok(unambiguous(tz.from_local_datetime(&t), t)?
                .with_timezone(&Local)
                .naive_local()),
        }
    }
    pub fn from_utc(self, t: Wall) -> Wall {
        match self {
            Self::Utc => t,
            Self::Floating => Local.from_utc_datetime(&t).naive_local(),
            Self::Named(tz) => tz.from_utc_datetime(&t).naive_local(),
        }
    }
    fn source(self, t: Wall) -> Wall {
        // Query boundaries can be ambiguous, e.g. a calendar day during a
        // clock change. Input dates are validated separately and strictly.
        if self == Self::Floating {
            return t;
        }
        Local
            .from_local_datetime(&t)
            .earliest()
            .map(|d| self.from_utc(d.naive_utc()))
            .unwrap_or(t)
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Rule {
    pub freq: Frequency,
    pub interval: u32,
    pub count: Option<u32>,
    pub until: Option<String>,
    pub wkst: u8,
    pub weekdays: Vec<(i8, u8)>,
    pub monthdays: Vec<i8>,
    pub months: Vec<u8>,
    pub clamp: bool,
}
impl Default for Rule {
    fn default() -> Self {
        Self {
            freq: Frequency::Once,
            interval: 1,
            count: None,
            until: None,
            wkst: 0,
            weekdays: vec![],
            monthdays: vec![],
            months: vec![],
            clamp: false,
        }
    }
}
impl Rule {
    pub fn validate(&self) -> Result<()> {
        ensure!(
            (1..=10000).contains(&self.interval),
            "Invalid recurrence interval"
        );
        ensure!(
            self.count.is_none_or(|n| (1..=50000).contains(&n)),
            "COUNT must be 1–50,000"
        );
        ensure!(
            self.count.is_none() || self.until.is_none(),
            "RRULE cannot combine COUNT and UNTIL"
        );
        ensure!(
            self.wkst < 7
                && self
                    .weekdays
                    .iter()
                    .all(|&(n, w)| (-5..=5).contains(&n) && w < 7),
            "Invalid BYDAY"
        );
        ensure!(
            self.monthdays
                .iter()
                .all(|&n| n != 0 && (-31..=31).contains(&n)),
            "Invalid BYMONTHDAY"
        );
        ensure!(
            self.months.iter().all(|&n| (1..=12).contains(&n)),
            "Invalid BYMONTH"
        );
        ensure!(
            self.weekdays.len() <= 31 && self.monthdays.len() <= 62 && self.months.len() <= 12,
            "Too many recurrence constraints"
        );
        if matches!(self.freq, Frequency::Weekly | Frequency::Daily) {
            ensure!(
                self.weekdays.iter().all(|&(n, _)| n == 0)
                    && self.monthdays.is_empty()
                    && self.months.is_empty(),
                "Unsupported daily or weekly recurrence filters"
            );
        }
        ensure!(
            self.months.is_empty() || self.freq == Frequency::Yearly,
            "BYMONTH requires YEARLY"
        );
        if self.freq == Frequency::Yearly
            && (!self.weekdays.is_empty() || !self.monthdays.is_empty())
        {
            ensure!(!self.months.is_empty(), "Yearly day rules need BYMONTH");
        }
        Ok(())
    }
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Series {
    /// Detached occurrence, indexed by the original wall time in the parent
    /// zone even when the replacement starts in a different zone.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub original: Option<(Stamp, Zone)>,
    pub uid: String,
    pub zone: Zone,
    pub start: Stamp,
    pub end: Stamp,
    pub rule: Rule,
    pub cap: Option<Stamp>,
    pub excluded: BTreeSet<Stamp>,
    pub extra: BTreeSet<Stamp>,
}
fn weekday(date: NaiveDate) -> u8 {
    date.weekday().num_days_from_monday() as u8
}
fn difference(day: u8, week_start: u8) -> u32 {
    ((7 + day - week_start) % 7) as u32
}
impl Series {
    pub fn zone_name(&self) -> &'static str {
        match self.zone {
            Zone::Floating => "Local",
            Zone::Utc => "UTC",
            Zone::Named(t) => t.name(),
        }
    }
    pub fn validate(&self) -> Result<()> {
        self.rule.validate()?;
        ensure!(
            self.original.is_none()
                || (self.rule.freq == Frequency::Once
                    && self.extra.is_empty()
                    && self.excluded.is_empty()),
            "An overridden event cannot repeat"
        );
        ensure!(
            !self.uid.is_empty()
                && self.uid.len() <= 1024
                && !self.uid.chars().any(char::is_control),
            "Invalid iCalendar UID"
        );
        ensure!(self.end >= self.start, "DTEND precedes DTSTART");
        ensure!(
            self.extra.len() + self.excluded.len() <= 20000,
            "Too many exceptions"
        );
        ensure!(
            self.rule.count.is_none() || self.cap.is_some(),
            "Missing recurrence limit"
        );
        Ok(())
    }
    pub(super) fn has_slot(&self, stamp: Stamp) -> bool {
        self.extra.contains(&stamp)
            || self.excluded.contains(&stamp)
            || (stamp >= self.start
                && self.cap.is_none_or(|end| stamp <= end)
                && self
                    .period(self.bucket(stamp.0.date()))
                    .is_some_and(|p| p.contains(&stamp.0)))
    }
    fn bucket(&self, day: NaiveDate) -> u32 {
        let start = self.start.0.date();
        let days = (day - start).num_days().max(0) as u32;
        let months = ((day.year() - start.year()) * 12 + day.month0() as i32
            - start.month0() as i32)
            .max(0) as u32;
        let index = match self.rule.freq {
            Frequency::Once => 0,
            Frequency::Daily => days,
            Frequency::Weekly => (days + difference(weekday(start), self.rule.wkst)) / 7,
            Frequency::Yearly => months / 12,
            _ => months,
        };
        index / self.rule.interval
    }
    // All candidates in one recurrence period. Dates are constructed from
    // the original anchor, avoiding drift on short months and leap years.
    fn period(&self, index: u32) -> Option<Vec<Wall>> {
        let start = self.start.0.date();
        let mut days = vec![];
        let rule = &self.rule;
        let n = rule.interval.checked_mul(index)?;
        let selected = |day| rule.weekdays.is_empty() || rule.weekdays.contains(&(0, weekday(day)));
        match rule.freq {
            Frequency::Once if index == 0 => days.push(start),
            Frequency::Once => return None,
            Frequency::Daily => {
                let day = start.checked_add_days(Days::new(n as u64))?;
                if selected(day) {
                    days.push(day);
                }
            }
            Frequency::Weekly => {
                let base = start.checked_add_days(Days::new(n as u64 * 7))?;
                if rule.weekdays.is_empty() {
                    days.push(base);
                } else {
                    let monday = base
                        .checked_sub_days(
                            Days::new(difference(weekday(start), rule.wkst) as u64),
                        )?;
                    for i in 0..7 {
                        let day = monday.checked_add_days(Days::new(i))?;
                        if selected(day) {
                            days.push(day);
                        }
                    }
                }
            }
            _ => {
                let months = if rule.freq == Frequency::Yearly {
                    n.checked_mul(12)?
                } else {
                    n
                };
                let anchor = start.with_day(1)?.checked_add_months(Months::new(months))?;
                let mut add_month = |first: NaiveDate| -> Option<()> {
                    let last = first.checked_add_months(Months::new(1))?.pred_opt()?.day();
                    if rule.monthdays.is_empty() && rule.weekdays.is_empty() {
                        let d = if rule.clamp {
                            start.day().min(last)
                        } else {
                            start.day()
                        };
                        if let Some(day) = first.with_day(d) {
                            days.push(day);
                        }
                    } else {
                        for d in 1..=last {
                            let day = first.with_day(d)?;
                            let back = last - d;
                            if !rule.monthdays.is_empty()
                                && !rule.monthdays.contains(&(d as i8))
                                && !rule.monthdays.contains(&(-1 - back as i8))
                            {
                                continue;
                            }
                            if !rule.weekdays.is_empty()
                                && !rule.weekdays.iter().any(|&(k, w)| {
                                    w == weekday(day)
                                        && (k == 0
                                            || k == 1 + ((d - 1) / 7) as i8
                                            || k == -1 - (back / 7) as i8
                                            || rule.clamp && k == 5 && back < 7)
                                })
                            {
                                continue;
                            }
                            days.push(day);
                        }
                    }
                    Some(())
                };
                if rule.months.is_empty() {
                    add_month(anchor)?;
                } else {
                    for &m in &rule.months {
                        add_month(anchor.with_month(m as u32)?)?;
                    }
                }
            }
        }
        if index == 0 {
            days.push(start);
        }
        days.sort_unstable();
        days.dedup();
        Some(
            days.into_iter()
                .filter(|d| *d >= start && d.year() <= 9998)
                .map(|d| d.and_time(self.start.0.time()))
                .collect(),
        )
    }
    fn charge(&self, budget: &mut usize) -> Result<()> {
        // Bound total work across the import, including filters that produce
        // no occurrences (for example, a yearly request for February 31).
        let days = match self.rule.freq {
            Frequency::Monthly | Frequency::Yearly
                if !self.rule.weekdays.is_empty() || !self.rule.monthdays.is_empty() =>
            {
                31 * self.rule.months.len().max(1)
            }
            _ => 1,
        };
        *budget = budget
            .checked_sub(days)
            .context("Calendar recurrence limit exceeded")?;
        Ok(())
    }
    fn cycle(&self) -> usize {
        match self.rule.freq {
            Frequency::Once => 1,
            Frequency::Daily => 7,
            Frequency::Weekly => 1,
            Frequency::Yearly => 400,
            _ => 4800,
        }
    }
    pub fn check_unbounded(&self, budget: &mut usize) -> Result<()> {
        if self.rule.freq == Frequency::Once {
            return Ok(());
        }
        // Calendar patterns repeat over a Gregorian 400-year cycle. Reject
        // impossible filters during import, before the calendar paints.
        for i in 1..=self.cycle() {
            self.charge(budget)?;
            let Some(dates) = self.period(i as u32) else {
                return Ok(());
            };
            if !dates.is_empty() {
                return Ok(());
            }
        }
        bail!("The repeat filters have no matching dates")
    }
    pub fn count_end(&self, n: u32, budget: &mut usize) -> Result<Stamp> {
        let mut count = 0;
        for i in 0.. {
            self.charge(budget)?;
            let dates = self
                .period(i)
                .context("Recurrence exceeds the calendar range")?;
            for t in dates {
                ensure!(t.year() <= 9998, "Invalid recurrence year");
                self.zone.local(t)?;
                count += 1;
                if n == count {
                    return Ok(Stamp(t));
                }
            }
        }
        unreachable!()
    }
    pub fn nearest(&self, at: Wall, forward: bool) -> Option<Wall> {
        let when = self.zone.source(at);
        let cap = self.cap.map(|s| s.0);
        let fits = |t: Wall| if forward { t >= at } else { t <= at };
        let extra = if forward {
            self.extra.range(Stamp(when)..).next()
        } else {
            self.extra.range(..=Stamp(when)).next_back()
        }
        .and_then(|s| self.zone.local(s.0).ok())
        .filter(|t| fits(*t));
        let base = || -> Option<Wall> {
            if (forward && cap.is_some_and(|end| when > end)) || (!forward && when < self.start.0) {
                return None;
            }
            let mut i = self.bucket(when.min(cap.unwrap_or(when)).date());
            for _ in 0..=(self.excluded.len() + 2)
                .saturating_mul(self.cycle())
                .min(100000)
            {
                let mut values = self.period(i)?;
                if !forward {
                    values.reverse();
                }
                for t in values {
                    if cap.is_some_and(|end| t > end) {
                        if forward {
                            return None;
                        }
                        continue;
                    }
                    if self.excluded.contains(&Stamp(t)) {
                        continue;
                    }
                    if let Ok(local) = self.zone.local(t)
                        && fits(local)
                    {
                        return Some(local);
                    }
                }
                if forward {
                    i = i.checked_add(1)?;
                    if let Some(end) = cap
                        && i > self.bucket(end.date())
                    {
                        return None;
                    }
                } else {
                    i = i.checked_sub(1)?;
                }
            }
            None
        };
        match (base(), extra) {
            (Some(a), Some(b)) => Some(if forward { a.min(b) } else { a.max(b) }),
            (v, None) | (None, v) => v,
        }
    }
}

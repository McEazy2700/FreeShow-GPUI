use crate::{Show, V, string};
use anyhow::{Context as _, Result, ensure};
use chrono::{Local, NaiveDate, TimeZone};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    sync::Arc,
};

pub(super) const LIMIT: usize = 1500;
const FIELDS: [&str; 10] = [
    "title",
    "author",
    "artist",
    "composer",
    "publisher",
    "copyright",
    "year",
    "CCLI",
    "number",
    "key",
];

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub(super) struct Entry {
    pub time: i64,
    pub name: String,
    pub metadata: BTreeMap<String, String>,
}

fn clean(raw: &str) -> Option<String> {
    let text = raw.trim();
    if text.is_empty()
        || text.starts_with(['/', '\\'])
        || text.contains("://")
        || text.starts_with("~/")
        || text.contains(":\\")
        || text.contains(":/")
        || text.contains('\\')
        || text
            .get(..5)
            .is_some_and(|v| v.eq_ignore_ascii_case("file:"))
    {
        return None;
    }
    let safe: String = text.chars().filter(|c| !c.is_control()).take(160).collect();
    let safe = safe.trim().to_owned();
    (!safe.is_empty()).then_some(safe)
}

impl Entry {
    pub fn from_show(s: &Show) -> Option<Self> {
        Self::from_fields(s.name(), &s.data["meta"], 0)
    }
    pub fn from_fields(name: &str, m: &V, time: i64) -> Option<Self> {
        let name = clean(name)?;
        let mut metadata = BTreeMap::new();
        for key in FIELDS {
            let v = if key == "CCLI" && m[key].is_null() {
                &m["ccli"]
            } else {
                &m[key]
            };
            let value = match v {
                V::String(v) => clean(v),
                V::Number(v) => Some(v.to_string()),
                _ => None,
            };
            if let Some(value) = value {
                metadata.insert(key.into(), value);
            }
        }
        Some(Self {
            time,
            name,
            metadata,
        })
    }
    pub fn field(&self, k: &str) -> &str {
        self.metadata.get(k).map(String::as_str).unwrap_or("")
    }
    pub fn song(&self, s: &Show) -> bool {
        string(&s.data["category"]).eq_ignore_ascii_case("song")
            || ["CCLI", "composer", "artist", "key"]
                .iter()
                .any(|k| !self.field(k).is_empty())
            || s.cues.iter().take(128).any(|c| {
                c.group
                    .get(..6)
                    .is_some_and(|s| s.eq_ignore_ascii_case("chorus"))
            })
    }
    pub fn local_time(&self) -> chrono::DateTime<Local> {
        Local
            .timestamp_millis_opt(self.time)
            .single()
            .expect("validated usage timestamp")
    }
    fn valid(&self) -> bool {
        (1..=253_402_300_799_999).contains(&self.time)
            && clean(&self.name).as_deref() == Some(&self.name)
            && self
                .metadata
                .iter()
                .all(|(k, v)| FIELDS.contains(&k.as_str()) && clean(v).as_ref() == Some(v))
    }
}

pub(super) type Rows = VecDeque<Arc<Entry>>;
#[derive(Default, Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(super) struct History {
    pub all: Rows,
    pub archive: Rows,
}
impl History {
    pub fn check(&self) -> Result<()> {
        for set in [&self.all, &self.archive] {
            ensure!(
                set.len() <= LIMIT && set.iter().all(|v| v.valid()),
                "Invalid usage history"
            );
        }
        Ok(())
    }
    pub fn add(&mut self, e: Arc<Entry>) {
        self.all.push_back(e);
        if self.all.len() > LIMIT {
            self.archive.push_back(self.all.pop_front().unwrap());
            if self.archive.len() > LIMIT {
                self.archive.pop_front();
            }
        }
    }
    pub fn archive_all(&mut self) -> Result<()> {
        ensure!(!self.all.is_empty(), "No history to archive");
        ensure!(
            self.archive.len() + self.all.len() <= LIMIT,
            "Export the archive before replacing it"
        );
        self.archive.append(&mut self.all);
        Ok(())
    }
    pub fn restore(&mut self) -> Result<()> {
        ensure!(!self.archive.is_empty(), "The archive is empty");
        ensure!(
            self.archive.len() + self.all.len() <= LIMIT,
            "The combined log exceeds 1,500 rows. Export either list instead"
        );
        self.archive.append(&mut self.all);
        std::mem::swap(&mut self.archive, &mut self.all);
        Ok(())
    }
    pub fn merge(&mut self, incoming: &Rows) -> Result<usize> {
        let fresh = {
            let mut known = self
                .all
                .iter()
                .chain(&self.archive)
                .cloned()
                .collect::<HashSet<_>>();
            incoming
                .iter()
                .filter(|r| known.insert((*r).clone()))
                .cloned()
                .collect::<Vec<_>>()
        };
        let count = fresh.len();
        ensure!(
            count + self.all.len() <= LIMIT,
            "Not enough space. Archive the current log first"
        );
        self.all.extend(fresh);
        self.all.make_contiguous().sort_by_key(|r| r.time);
        Ok(count)
    }
}

#[derive(Default, Clone)]
pub(super) struct Filter {
    query: String,
    from: Option<NaiveDate>,
    to: Option<NaiveDate>,
}
impl Filter {
    pub fn parse(query: &str, from: &str, to: &str) -> Result<Self> {
        let date = |s: &str| {
            (!s.trim().is_empty())
                .then(|| NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d"))
                .transpose()
                .context("Enter a valid YYYY-MM-DD date")
        };
        let (from, to) = (date(from)?, date(to)?);
        ensure!(
            from.zip(to).is_none_or(|(a, b)| a <= b),
            "End date precedes start date"
        );
        ensure!(query.len() <= 256, "Use a shorter search");
        Ok(Self {
            query: query.trim().to_lowercase(),
            from,
            to,
        })
    }
    pub fn select(&self, rows: &Rows) -> Vec<Arc<Entry>> {
        rows.iter()
            .filter(|e| {
                if self.from.is_some() || self.to.is_some() {
                    let day = e.local_time().date_naive();
                    if self.from.is_some_and(|x| x > day) || self.to.is_some_and(|x| x < day) {
                        return false;
                    }
                }
                self.query.is_empty()
                    || e.name.to_lowercase().contains(&self.query)
                    || e.metadata
                        .values()
                        .any(|v| v.to_lowercase().contains(&self.query))
            })
            .cloned()
            .collect()
    }
}

pub(super) fn summary(rows: &[Arc<Entry>]) -> Vec<(Arc<Entry>, usize)> {
    let mut totals = BTreeMap::new();
    for e in rows {
        let key = if !e.field("CCLI").is_empty() {
            (String::new(), e.field("CCLI").to_string())
        } else {
            (e.name.to_lowercase(), e.field("author").to_lowercase())
        };
        let v = totals.entry(key).or_insert((e.clone(), 0));
        v.1 += 1;
        if e.time > v.0.time {
            v.0 = e.clone();
        }
    }
    let mut result = totals.into_values().collect::<Vec<_>>();
    result.sort_by_cached_key(|(e, n)| (std::cmp::Reverse(*n), e.name.to_lowercase()));
    result
}

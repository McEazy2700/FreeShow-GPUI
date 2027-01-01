//! Three-way merge against the last reviewed plan. Only the operator can
//! install the candidate. Never delete local shows or overwrite slide data.
use super::model::{Item, Plan, number};
use crate::{Project, Show, V, json, string};
use anyhow::{Context, Result, ensure};
use serde::Deserialize;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

#[derive(serde::Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(super) struct Snapshot {
    name: String,
    date: String,
    items: Vec<Item>,
}

impl Plan {
    pub(super) fn snapshot(&self) -> Snapshot {
        Snapshot {
            name: format!("{} • {}", self.service.name, self.plan.name),
            date: self.plan.date.clone(),
            items: self.items.clone(),
        }
    }
    pub(super) fn linked(&self, p: &Project) -> bool {
        let Some(doc) = p.interchange_data.as_deref() else {
            return false;
        };
        let source = &doc["manifest"]["project"]["gpuiServices"];
        number(&self.service.id).is_ok()
            && number(&self.plan.id).is_ok()
            && source["type"] == self.service.id
            && source["plan"] == self.plan.id
    }
}
impl Snapshot {
    fn index(&self) -> Result<HashMap<&str, &Item>> {
        ensure!(
            (1..=1000).contains(&self.items.len())
                && self.name.len() <= 1600
                && self.date.len() <= 10,
            "Invalid saved plan"
        );
        let mut map = HashMap::new();
        for item in &self.items {
            ensure!(
                map.insert(number(&item.id)?, item).is_none()
                    && item.title.len() <= 720
                    && item.seconds <= 86400
                    && matches!(item.kind.as_str(), "header" | "song" | "media" | "item"),
                "Invalid or duplicate saved plan item"
            );
        }
        Ok(map)
    }
}

#[derive(Default)]
pub(super) struct Report {
    pub changes: Vec<String>,
    pub conflicts: Vec<String>,
    pub order: Vec<String>,
}
pub(super) struct Comparison {
    pub project: Option<Project>,
    pub report: Report,
}

fn unlocked(item: &V) -> Result<()> {
    ensure!(
        item.is_object()
            && ["locked", "readOnly", "gpuiProtected", "sectionsLocked"]
                .iter()
                .all(|k| item.get(*k).is_none_or(|f| f == false)),
        "This service contains locked or invalid rows. Open a separate copy instead."
    );
    Ok(())
}

// Flatten both native editable slots and intervening sections or opaque
// references. Rebuild the original gap representation only after validation.
struct Row {
    slot: V,
    show: Option<Arc<Show>>,
}
impl Row {
    fn entry(&self) -> &V {
        if self.show.is_some() {
            &self.slot["entry"]
        } else {
            &self.slot
        }
    }
    fn linked(&self) -> Result<Option<&str>> {
        let entry = self.entry();
        let Some(id) = entry.get("gpuiPlanItem") else {
            return Ok(None);
        };
        let key = number(string(id))?;
        ensure!(
            entry.get("providerItemId").is_none_or(|v| v == key),
            "The plan item link was changed"
        );
        ensure!(
            if self.show.is_some() {
                entry["type"] == "show"
            } else {
                entry["type"] == "section"
            },
            "A linked item changed type"
        );
        Ok(Some(key))
    }
    fn new(item: &Item) -> Self {
        if item.kind == "header" {
            return Self {
                slot: item.section(),
                show: None,
            };
        }
        let show = Arc::new(item.placeholder());
        Self {
            slot: json!({"entry":item.entry(&show)}),
            show: Some(show),
        }
    }
    fn title(&self) -> &str {
        self.show
            .as_ref()
            .map_or_else(|| string(&self.slot["name"]), |s| s.name())
    }
    fn merge(&mut self, old: &Item, new: &Item, report: &mut Report) -> Result<()> {
        ensure!(
            old.kind == new.kind && (old.kind == "header") == self.show.is_none(),
            "An item changed type. Review a new service copy instead."
        );
        let entry = if self.show.is_some() {
            &mut self.slot["entry"]
        } else {
            &mut self.slot
        };
        if old.title != new.title {
            let can_rename = entry["name"] == old.title
                && self
                    .show
                    .as_ref()
                    .is_none_or(|s| s.data["gpuiPlaceholder"] == true && s.name() == old.title);
            if can_rename {
                entry["name"] = json!(new.title);
                if let Some(s) = &mut self.show {
                    Arc::make_mut(s).data["name"] = json!(new.title);
                }
                report
                    .changes
                    .push(format!("Rename {} → {}", old.title, new.title));
            } else if entry["name"] != new.title
                || self.show.as_ref().is_some_and(|s| s.name() != new.title)
            {
                report.conflicts.push(format!(
                    "Keep local title • {} (plan now “{}”)",
                    old.title, new.title
                ));
            }
        }
        if old.seconds != new.seconds {
            if entry["scheduleLength"] == old.seconds {
                entry["scheduleLength"] = json!(new.seconds);
                report.changes.push(format!(
                    "{} • {} s → {} s",
                    new.title, old.seconds, new.seconds
                ));
            } else if entry["scheduleLength"] != new.seconds {
                report.conflicts.push(format!(
                    "Keep local duration • {} (plan now {} s)",
                    new.title, new.seconds
                ));
            }
        }
        Ok(())
    }
}
fn unpack(p: &mut Project) -> Result<Vec<Row>> {
    ensure!(
        !p.shows.is_empty() && p.shows.len() <= 20000,
        "Invalid service size"
    );
    let data = Arc::make_mut(
        p.interchange_data
            .as_mut()
            .context("Missing service metadata")?,
    );
    unlocked(&data["manifest"])?;
    unlocked(&data["manifest"]["project"])?;
    let mut rows = vec![];
    let mut keys = HashSet::new();
    let gap = |rows: &mut Vec<Row>, v: V| -> Result<()> {
        if v.is_null() {
            return Ok(());
        }
        let V::Array(list) = v else {
            anyhow::bail!("Invalid service boundary")
        };
        ensure!(rows.len() + list.len() <= 20000, "Too many service rows");
        for slot in list {
            unlocked(&slot)?;
            rows.push(Row { slot, show: None });
        }
        Ok(())
    };
    let entries = data["entries"]
        .as_object_mut()
        .context("Invalid service entries")?;
    for show in std::mem::take(&mut p.shows) {
        ensure!(keys.insert(show.key.clone()), "Duplicate show key");
        unlocked(&show.data)?;
        let mut slot = entries.remove(&show.key).unwrap_or(V::Null);
        if !slot.is_null() {
            unlocked(&slot)?;
            if !slot["entry"].is_null() {
                unlocked(&slot["entry"])?;
            }
            gap(&mut rows, slot["before"].take())?;
        }
        rows.push(Row {
            slot,
            show: Some(show),
        });
    }
    ensure!(
        entries
            .values()
            .all(|v| v["before"].is_null() || v["before"].as_array().is_some_and(Vec::is_empty)),
        "Resolve missing local rows first"
    );
    gap(&mut rows, data["after"].take())?;
    Ok(rows)
}
fn pack(p: &mut Project, rows: Vec<Row>, report: &mut Report) -> Result<()> {
    ensure!(rows.len() <= 20000, "Too many service rows");
    let data = Arc::make_mut(
        p.interchange_data
            .as_mut()
            .context("Missing service metadata")?,
    );
    let mut pending = Vec::new();
    for Row { mut slot, show } in rows {
        if let Some(show) = show {
            ensure!(
                data["entries"].get(&show.key).is_none(),
                "Duplicate show key"
            );
            report.order.push(format!(
                "{}   {}",
                p.shows.len() + 1,
                show.name().chars().take(180).collect::<String>()
            ));
            if !slot.is_null() || !pending.is_empty() {
                slot["before"] = V::Array(std::mem::take(&mut pending));
                data["entries"][&show.key] = slot;
            }
            p.shows.push(show);
        } else {
            report.order.push(format!(
                "— {} —",
                string(&slot["name"]).chars().take(180).collect::<String>()
            ));
            pending.push(slot);
        }
    }
    data["after"] = V::Array(pending);
    Ok(())
}

/// Older native imports saved row IDs but no comparison snapshot. Establish
/// a baseline only if every item still has an unambiguous counterpart. Never
/// infer a missing show ID from the title or import a controller-selected link.
fn establish(mut p: Project, next: Snapshot) -> Result<Comparison> {
    next.index()?;
    let mut rows = unpack(&mut p)?;
    let mut report = Report::default();
    const NOTICE: &str = "Older service order differs. Open a separate service copy instead.";
    ensure!(rows.len() == next.items.len(), NOTICE);
    for (row, item) in rows.iter_mut().zip(&next.items) {
        if item.kind == "header" {
            ensure!(
                row.show.is_none()
                    && row.slot["type"] == "section"
                    && row.title() == item.title
                    && ["gpuiPlanItem", "providerItemId"]
                        .iter()
                        .all(|k| row.slot.get(*k).is_none_or(|v| v == &item.id)),
                NOTICE
            );
            row.slot["gpuiPlanItem"] = json!(item.id);
            row.slot["providerItemId"] = json!(item.id);
        } else {
            ensure!(
                row.show.is_some() && row.linked()? == Some(item.id.as_str()),
                NOTICE
            );
            row.slot["entry"]["providerItemId"] = json!(item.id);
        }
    }
    report.changes.push("Link this older service to the current plan for future comparisons. Existing titles, order and durations stay unchanged.".into());
    pack(&mut p, rows, &mut report)?;
    Arc::make_mut(p.interchange_data.as_mut().unwrap())["manifest"]["project"]["gpuiServices"]["snapshot"] =
        json!(next);
    Ok(Comparison {
        project: Some(p),
        report,
    })
}

pub(super) fn compare(mut p: Project, plan: &Plan) -> Result<Comparison> {
    ensure!(plan.linked(&p), "Select the plan linked to this service");
    let doc = p.interchange_data.as_deref().context("No prior plan")?;
    let Some(saved) = doc["manifest"]["project"]["gpuiServices"].get("snapshot") else {
        return establish(p, plan.snapshot());
    };
    ensure!(
        saved["items"].as_array().is_some_and(|v| v.len() <= 1000),
        "No saved plan comparison. Open a new service copy."
    );
    let old = Snapshot::deserialize(saved).context("Invalid saved plan comparison")?;
    let next = plan.snapshot();
    let before = old.index()?;
    let incoming = next.index()?;
    let mut report = Report::default();
    if old == next {
        return Ok(Comparison {
            project: None,
            report,
        });
    }
    let mut rows = unpack(&mut p)?;
    let mut by_key = HashMap::new();
    let mut order = vec![];
    for (index, row) in rows.iter().enumerate() {
        let Some(key) = row.linked()? else { continue };
        ensure!(
            by_key.insert(key.to_owned(), index).is_none(),
            "Duplicate plan item links. Open a separate copy."
        );
        order.push(key.to_owned());
        if !incoming.contains_key(key) && before.contains_key(key) {
            report.conflicts.push(format!(
                "Removed from plan • keep “{}” locally",
                row.title().chars().take(180).collect::<String>()
            ));
        }
    }
    let clean = order.len() == rows.len()
        && order
            .iter()
            .map(String::as_str)
            .eq(old.items.iter().map(|v| v.id.as_str()))
        && order.iter().all(|key| incoming.contains_key(key.as_str()));
    if !clean {
        report
            .conflicts
            .push("Keep local order and sections. Append new items at the end.".into());
    }
    for item in &next.items {
        let key = item.id.as_str();
        match (by_key.get(key), before.get(key)) {
            (Some(i), Some(old)) => rows[*i].merge(old, item, &mut report)?,
            (None, Some(_)) => report
                .conflicts
                .push(format!("Keep local removal • {}", item.title)),
            (Some(_), None) => report
                .conflicts
                .push(format!("Keep returning local item • {}", item.title)),
            (None, None) => {
                rows.push(Row::new(item));
                report.changes.push(format!(
                    "Add {} • {}",
                    if item.kind == "header" {
                        "section"
                    } else {
                        "blank show"
                    },
                    item.title
                ));
            }
        }
    }
    if clean {
        let positions: HashMap<&str, usize> = next
            .items
            .iter()
            .enumerate()
            .map(|(n, v)| (v.id.as_str(), n))
            .collect();
        if !order
            .iter()
            .map(String::as_str)
            .eq(next.items.iter().map(|v| v.id.as_str()))
        {
            report.changes.push("Follow the updated plan order".into());
        }
        rows.sort_by_key(|row| positions[string(&row.entry()["gpuiPlanItem"])]);
    }
    for (label, current, prior, value) in [
        ("Service name", &mut p.name, &old.name, &next.name),
        ("Date", &mut p.date, &old.date, &next.date),
    ] {
        if prior != value && !value.is_empty() {
            if current == prior {
                report.changes.push(format!("{label} • {prior} → {value}"));
                current.clone_from(value);
            } else if current != value {
                report
                    .conflicts
                    .push(format!("Keep local {label} (plan now “{value}”)"));
            }
        }
    }
    pack(&mut p, rows, &mut report)?;
    let data = Arc::make_mut(p.interchange_data.as_mut().unwrap());
    data["manifest"]["project"]["gpuiServices"]["snapshot"] = json!(next);
    Ok(Comparison {
        project: Some(p),
        report,
    })
}

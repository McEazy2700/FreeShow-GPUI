use crate::{Arc, Project, Show, V, id, json, string};
use anyhow::{Context, Result, ensure};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Choice {
    pub id: String,
    pub name: String,
    pub date: String,
}
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Query {
    Services,
    Plans(Choice),
    Items(Choice, Choice),
}
pub(super) fn number(id: &str) -> Result<&str> {
    ensure!(
        !id.is_empty() && id.len() <= 20 && id.bytes().all(|c| c.is_ascii_digit()),
        "Invalid Planning Center ID"
    );
    Ok(id)
}
fn label(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(180)
        .collect()
}
fn key(s: &str) -> String {
    label(s).to_lowercase()
}
fn date(s: &str) -> String {
    chrono::NaiveDate::parse_from_str(s.get(..10).unwrap_or(""), "%Y-%m-%d")
        .map(|d| d.to_string())
        .unwrap_or_default()
}
impl Query {
    pub fn parse(&self, mut rows: Vec<V>) -> Result<Sheet> {
        ensure!(
            rows.len() <= 1000,
            "A service list can have up to 1,000 entries"
        );
        let mut choices = vec![];
        let mut ids = HashSet::new();
        let mut items = vec![];
        if matches!(self, Self::Items(..)) {
            rows.sort_by_key(|r| r["attributes"]["sequence"].as_u64().unwrap_or(u64::MAX));
        }
        for r in rows {
            let id = number(string(&r["id"]))?.to_owned();
            ensure!(
                ids.insert(id.clone()),
                "Duplicate ID in plan data. Reload the list."
            );
            let a = &r["attributes"];
            let kind = string(&r["type"]);
            let title = label(string(&a["title"]));
            match self {
                Self::Services => {
                    let name = label(string(&a["name"]));
                    ensure!(
                        kind == "ServiceType" && !name.is_empty(),
                        "Expected service types"
                    );
                    choices.push(Choice {
                        id,
                        name,
                        date: String::new(),
                    });
                }
                Self::Plans(_) => {
                    ensure!(kind == "Plan", "Expected a list of plans");
                    let date = date(string(&a["sort_date"]));
                    let dates = label(string(&a["dates"]));
                    let series = label(string(&a["series_title"]));
                    let name = if !title.is_empty() {
                        title
                    } else if !series.is_empty() {
                        series
                    } else if !dates.is_empty() {
                        dates
                    } else {
                        format!("Plan {id}")
                    };
                    choices.push(Choice { id, name, date });
                }
                Self::Items(..) => {
                    ensure!(kind == "Item", "Expected Planning Center plan items");
                    let kind = string(&a["item_type"]);
                    ensure!(
                        matches!(kind, "header" | "item" | "song" | "media"),
                        "Unexpected service item type"
                    );
                    items.push(Item {
                        id,
                        title: if title.is_empty() {
                            format!("Untitled {kind}")
                        } else {
                            title
                        },
                        kind: kind.to_owned(),
                        seconds: a["length"].as_u64().unwrap_or(0).min(86400),
                    });
                }
            }
        }
        if let Self::Items(service, plan) = self {
            ensure!(
                items.iter().any(|i| i.kind != "header"),
                "This plan contains no items"
            );
            return Ok(Sheet::Preview(Plan {
                service: service.clone(),
                plan: plan.clone(),
                items,
            }));
        }
        Ok(Sheet::List(self.clone(), choices))
    }
}
pub(super) enum Sheet {
    List(Query, Vec<Choice>),
    Preview(Plan),
}
#[derive(Clone)]
pub(super) struct Plan {
    pub service: Choice,
    pub plan: Choice,
    pub items: Vec<Item>,
}
#[derive(Clone, Debug, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Item {
    pub id: String,
    pub title: String,
    pub kind: String,
    pub seconds: u64,
}
impl Item {
    pub fn section(&self) -> V {
        json!({"type":"section","id":id(),"name":self.title,"scheduleLength":self.seconds,"gpuiPlanItem":self.id,"providerItemId":self.id})
    }
    pub fn entry(&self, show: &Show) -> V {
        json!({"id":show.key,"type":"show","name":show.name(),"scheduleLength":self.seconds,"gpuiPlanItem":self.id,"providerItemId":self.id})
    }
    pub fn placeholder(&self) -> Show {
        let mut show = Show::new(&self.title, &[("Placeholder", "")]);
        show.data["gpuiPlaceholder"] = json!(true);
        show.data["origin"] = json!("planningcenter");
        show
    }
}
impl Plan {
    pub fn matches(&self, local: &Project) -> Vec<Option<usize>> {
        // Ambiguous names remain placeholders, including repeated arrangements.
        let mut by_name = HashMap::new();
        for (i, s) in local.shows.iter().enumerate() {
            by_name
                .entry(key(s.name()))
                .and_modify(|entry| *entry = None)
                .or_insert(Some(i));
        }
        self.items
            .iter()
            .map(|i| {
                if matches!(i.kind.as_str(), "header" | "media") {
                    return None;
                }
                by_name.get(&key(&i.title)).copied().flatten()
            })
            .collect()
    }
    pub fn build(&self, local: &Project, use_local: bool) -> Result<Project> {
        let mut p = Project::empty();
        p.shows.clear();
        p.name = format!("{} • {}", self.service.name, self.plan.name);
        if !self.plan.date.is_empty() {
            p.date = self.plan.date.clone();
        }
        let mut pending = vec![];
        let mut entries = json!({});
        let mut bytes = 0usize;
        let mut cache = HashMap::new();
        for (row, matched) in self.items.iter().zip(self.matches(local)) {
            if row.kind == "header" {
                pending.push(row.section());
                continue;
            }
            let show = if let Some(i) = matched.filter(|_| use_local) {
                let source = &local.shows[i];
                let len = match cache.get(&i) {
                    Some(n) => *n,
                    None => {
                        let n = source.export()?.len();
                        cache.insert(i, n);
                        n
                    }
                };
                bytes += len;
                ensure!(
                    bytes <= 48 * 1024 * 1024,
                    "Matched shows exceed 48 MiB. Use placeholders instead."
                );
                let mut copy = (**source).clone();
                copy.key = id();
                copy
            } else {
                row.placeholder()
            };
            entries[&show.key] =
                json!({"before":std::mem::take(&mut pending),"entry":row.entry(&show)});
            p.shows.push(Arc::new(show));
        }
        ensure!(!p.shows.is_empty(), "Choose a plan containing items");
        p.interchange_data = Some(Arc::new(json!({
            "manifest":{"project":{"id":id(),"created":chrono::Utc::now().timestamp_millis(),"parent":"/","gpuiServices":{"type":self.service.id,"plan":self.plan.id,"snapshot":self.snapshot()}},"parentFolder":""},
            "entries":entries,"after":pending
        })));
        Ok(p)
    }
}
pub(super) fn offline(bytes: &[u8]) -> Result<Sheet> {
    ensure!(
        bytes.len() <= 2 * 1024 * 1024,
        "Choose a JSON file up to 2 MiB"
    );
    let mut v: V = serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
        .context("Invalid plan JSON")?;
    let choice = |name: &str| Choice {
        id: String::new(),
        name: name.into(),
        date: String::new(),
    };
    let mut plan = choice("Plan");
    if let Some(meta) = v["plan"]["attributes"].as_object() {
        let title = label(meta.get("title").and_then(V::as_str).unwrap_or(""));
        if !title.is_empty() {
            plan.name = title;
        }
        plan.date = date(meta.get("sort_date").and_then(V::as_str).unwrap_or(""));
    }
    ensure!(
        v["links"]["next"].is_null()
            && !v["meta"]["next"]["offset"].is_number()
            && v["meta"]["total_count"]
                .as_u64()
                .is_none_or(|count| count == v["data"].as_array().map_or(0, Vec::len) as u64),
        "This is a partial plan. Load all items before import."
    );
    let Some(V::Array(rows)) = v.get_mut("data").map(V::take) else {
        anyhow::bail!("Expected plan item data")
    };
    let mut service = choice("Services");
    if let Some(id) = v["plan"].get("id") {
        plan.id = number(string(id))?.to_owned();
    }
    let relationship = &v["plan"]["relationships"]["service_type"]["data"];
    let top = &v["service_type"];
    if let Some(id) = top.get("id").or_else(|| relationship.get("id")) {
        service.id = number(string(id))?.to_owned();
        ensure!(
            relationship.get("id").is_none_or(|other| other == id),
            "Conflicting service IDs"
        );
    }
    let name = label(string(&top["attributes"]["name"]));
    if !name.is_empty() {
        service.name = name;
    }
    Query::Items(service, plan).parse(rows)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn example() -> Plan {
        let b = json!({"plan":{"attributes":{"title":"Local event","sort_date":"2025-04-01T12:00:00Z"}},"data":[
            {"id":"2","type":"Item","attributes":{"title":"W E L C O M E","item_type":"song","sequence":2,"length":97,"notes":"private sentry"}},
            {"id":"1","type":"Item","attributes":{"title":"Opening","item_type":"header","sequence":1}},
            {"id":"3","type":"Item","attributes":{"title":"W E L C O M E","item_type":"song","sequence":3}},
            {"id":"4","type":"Item","attributes":{"title":"clip","item_type":"media","sequence":4,"attachment":"private sentry"}},
            {"id":"5","type":"Item","attributes":{"title":"End","item_type":"header","sequence":5}}
        ]});
        let Sheet::Preview(plan) = offline(&serde_json::to_vec(&b).unwrap()).unwrap() else {
            panic!()
        };
        plan
    }
    #[test]
    fn order_and_duration_survive_project_exchange_without_private_response_data() {
        let plan = example();
        let mut project = Project::empty();
        project.shows = vec![
            Arc::new(Show::new("w e l c o m e", &[("One", "Sample")])),
            Arc::new(Show::new("clip", &[("Two", "Private")])),
        ];
        let blank = plan.build(&project, false).unwrap();
        assert!(blank.shows.iter().all(|s| s.cues[0].text.is_empty()));
        let matched = plan.build(&project, true).unwrap();
        assert_eq!(matched.date, "2025-04-01");
        assert_eq!(matched.shows.len(), 3);
        assert_eq!(matched.shows[0].cues[0].text, "Sample");
        assert_ne!(matched.shows[1].key, matched.shows[0].key);
        assert!(matched.shows[2].cues[0].text.is_empty());
        assert_eq!(matched.section(0), Some("Opening"));
        let payload = String::from_utf8(matched.interchange().unwrap()).unwrap();
        assert!(!payload.contains("private sentry"));
        let doc: V = serde_json::from_str(&payload).unwrap();
        assert_eq!(doc["project"]["shows"][1]["scheduleLength"], 97);
        assert_eq!(doc["project"]["shows"][4]["name"], "End");
        assert_eq!(Project::from_data(doc).unwrap().shows.len(), 3);
        project.shows.push(project.shows[0].clone());
        assert!(plan.matches(&project).iter().all(Option::is_none));
    }
    #[test]
    fn rejects_non_item_ids_partial_documents_and_duplicate_entries() {
        let item = json!({"id":"1","type":"Item","attributes":{"title":"A","item_type":"item"}});
        for doc in [
            json!({}),
            json!([]),
            json!("bad root"),
            json!(true),
            json!({"data":[item,item]}),
            json!({"data":[item],"links":{"next":"https://example.invalid"}}),
            json!({"data":[item],"meta":{"total_count":2}}),
            json!({"data":[{"id":"bad","type":"Item","attributes":{"item_type":"item"}}]}),
        ] {
            assert!(offline(&serde_json::to_vec(&doc).unwrap()).is_err());
        }
    }
}

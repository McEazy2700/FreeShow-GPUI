//! Standard FreeShow category IDs live on the show. Definitions live in
//! the project manifest, so edits also work on imported and packed projects.
use super::*;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Filter {
    #[default]
    All,
    Visible,
    Archive,
    Favorites,
    Unlabeled,
    Category(String),
    Smart(String),
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub(crate) enum Kind {
    #[default]
    Title,
    Author,
    Text,
    Metadata,
    Slides,
    Media,
    Locked,
}
impl Kind {
    pub(super) const ALL: [Self; 7] = [
        Self::Title,
        Self::Author,
        Self::Text,
        Self::Metadata,
        Self::Slides,
        Self::Media,
        Self::Locked,
    ];
    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Title => "Title",
            Self::Author => "Author or artist",
            Self::Text => "Slide text",
            Self::Metadata => "Metadata",
            Self::Slides => "Min. slides",
            Self::Media => "Has media",
            Self::Locked => "Locked",
        }
    }
    pub(super) fn needs_text(self) -> bool {
        !matches!(self, Self::Locked | Self::Media)
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Rule {
    pub name: String,
    pub kind: Kind,
    pub value: String,
}
impl Rule {
    fn new(name: &str, kind: Kind, value: &str) -> Result<Self> {
        let value = if kind.needs_text() { value.trim() } else { "" };
        ensure!(
            value.len() <= 256 && (!kind.needs_text() || !value.is_empty()),
            "Enter a rule value up to 256 bytes"
        );
        if kind == Kind::Slides {
            ensure!(
                value.parse::<usize>().is_ok_and(|n| n > 0),
                "Enter a positive slide count"
            );
        }
        Ok(Self {
            name: label(name)?,
            kind,
            value: value.to_lowercase(),
        })
    }
    fn matches(&self, s: &Show) -> bool {
        let has = |text: &str| text.to_lowercase().contains(&self.value);
        let meta = &s.data["meta"];
        match self.kind {
            Kind::Title => has(s.name()),
            Kind::Author => ["author", "composer", "artist", "writer"]
                .iter()
                .any(|k| has(string(&meta[*k]))),
            Kind::Text => s.cues.iter().any(|c| has(&c.text)),
            Kind::Metadata => {
                meta.as_object()
                    .into_iter()
                    .flat_map(|m| m.values())
                    .any(|v| match v {
                        V::String(text) => has(text),
                        V::Number(n) => has(&n.to_string()),
                        V::Array(values) => values.iter().filter_map(V::as_str).any(has),
                        _ => false,
                    })
            }
            Kind::Slides => self.value.parse::<usize>().is_ok_and(|n| s.cues.len() >= n),
            Kind::Media => {
                s.data["media"].as_object().is_some_and(|m| !m.is_empty())
                    || s.cues
                        .iter()
                        .any(|c| c.layers.iter().any(|l| l.image.is_some()))
            }
            Kind::Locked => s.data["locked"] == true,
        }
    }
}
pub(super) fn doc(p: &Project) -> &V {
    &p.interchange_data.as_deref().unwrap_or(&V::Null)["manifest"]
}
pub(super) fn manifest(p: &mut Project) -> Result<&mut V> {
    let data = Arc::make_mut(
        p.interchange_data
            .get_or_insert_with(|| Arc::new(json!({}))),
    );
    ensure!(data.is_object(), "Invalid project data");
    if data["manifest"].is_null() {
        data["manifest"] = json!({"project":{"id":id(),"created":chrono::Utc::now().timestamp_millis(),"parent":"/"},"parentFolder":""});
    }
    ensure!(
        data["manifest"]["project"].is_object(),
        "Invalid project metadata"
    );
    Ok(&mut data["manifest"])
}
fn table<'a>(p: &'a mut Project, k: &str) -> Result<&'a mut serde_json::Map<String, V>> {
    let m = manifest(p)?;
    if m[k].is_null() {
        m[k] = json!({});
    }
    m[k].as_object_mut().context("Invalid category metadata")
}
pub(crate) fn favorite(s: &Show) -> bool {
    s.data["gpuiFavorite"]
        .as_bool()
        .unwrap_or_else(|| s.data["favourite"] == true || s.data["favorite"] == true)
}
pub(super) fn category(s: &Show) -> &str {
    string(&s.data["category"])
}
pub(super) fn title(v: &V) -> &str {
    match string(&v["name"]) {
        "category.song" => "Song",
        "category.presentation" => "Presentation",
        text => text,
    }
}
pub(super) fn name<'a>(p: &'a Project, s: &'a Show) -> &'a str {
    let key = category(s);
    match title(&doc(p)["categories"][key]) {
        "" if key.is_empty() => "Uncategorized",
        "" => key,
        n => n,
    }
}
pub(crate) struct Scope {
    filter: Filter,
    keys: HashSet<String>,
    rule: Option<Rule>,
}
impl Scope {
    pub(crate) fn matches(&self, s: &Show) -> bool {
        let key = category(s);
        match &self.filter {
            Filter::All => true,
            Filter::Visible => !self.keys.contains(key) && s.data["private"] != true,
            Filter::Archive => self.keys.contains(key) || s.data["private"] == true,
            Filter::Favorites => favorite(s),
            Filter::Unlabeled => key.is_empty() || !self.keys.contains(key),
            Filter::Category(target) => key == target,
            Filter::Smart(_) => self.rule.as_ref().is_some_and(|r| r.matches(s)),
        }
    }
}
impl Filter {
    pub(super) fn rule(&self, p: &Project) -> Option<Rule> {
        let Self::Smart(key) = self else { return None };
        let r = doc(p)["gpuiSmartCategories"].get(key)?;
        let rule = serde_json::from_value::<Rule>(r.clone()).ok()?;
        Rule::new(&rule.name, rule.kind, &rule.value).ok()
    }
    pub(crate) fn scope(&self, p: &Project) -> Option<Scope> {
        if *self == Self::All {
            return None;
        }
        let keys = if matches!(self, Self::Unlabeled | Self::Visible | Self::Archive) {
            doc(p)["categories"]
                .as_object()
                .into_iter()
                .flatten()
                .filter(|(_, v)| *self == Self::Unlabeled || v["isArchive"] == true)
                .map(|(k, _)| k.clone())
                .collect()
        } else {
            HashSet::new()
        };
        Some(Scope {
            filter: self.clone(),
            keys,
            rule: self.rule(p),
        })
    }
    pub(crate) fn label<'a>(&self, p: &'a Project) -> &'a str {
        match self {
            Self::All => "All shows",
            Self::Visible => "Active",
            Self::Archive => "Archived & private",
            Self::Favorites => "Favorites",
            Self::Unlabeled => "Uncategorized",
            Self::Category(k) => title(&doc(p)["categories"][k]),
            Self::Smart(k) => title(&doc(p)["gpuiSmartCategories"][k]),
        }
    }
}
pub(super) fn assign(p: &mut Project, i: usize, category: Option<&str>, star: bool) -> Result<()> {
    if let Some(key) = category {
        ensure!(doc(p)["categories"][key].is_object(), "Missing category");
    }
    let show = p.shows.get_mut(i).context("Select a show")?;
    ensure!(show.data["locked"] != true, "This show is locked");
    let entry = &p.interchange_data.as_deref().unwrap_or(&V::Null)["entries"][&show.key]["entry"];
    ensure!(
        matches!(string(&entry["type"]), "" | "show"),
        "Select a show instead of a media cue"
    );
    let show = Arc::make_mut(show);
    if star {
        show.data["gpuiFavorite"] = json!(!favorite(show));
    } else {
        show.data["category"] = json!(category);
    }
    Ok(())
}
pub(super) fn save_category(
    p: &mut Project,
    key: Option<&str>,
    name: &str,
    smart: Option<(Kind, &str)>,
) -> Result<Filter> {
    let name = label(name)?;
    let table = table(
        p,
        if smart.is_some() {
            "gpuiSmartCategories"
        } else {
            "categories"
        },
    )?;
    ensure!(table.len() < 1000 || key.is_some(), "Too many categories");
    ensure!(!table.iter().any(|(k,v)|Some(k.as_str())!=key && title(v).to_lowercase()==name.to_lowercase()),"That category already exists");
    if let Some(k) = key {
        ensure!(table.get(k).is_some_and(V::is_object), "Missing category");
    }
    let key = key.map(str::to_owned).unwrap_or_else(id);
    if let Some((kind, value)) = smart {
        table.insert(
            key.clone(),
            serde_json::to_value(Rule::new(&name, kind, value)?)?,
        );
        Ok(Filter::Smart(key))
    } else {
        let v = table
            .entry(key.clone())
            .or_insert_with(|| json!({"icon":"shows"}));
        v["name"] = json!(name);
        v.as_object_mut().unwrap().remove("default");
        Ok(Filter::Category(key))
    }
}
pub(super) fn archive_category(p: &mut Project, key: &str) -> Result<()> {
    let v = table(p, "categories")?
        .get_mut(key)
        .filter(|v| v.is_object())
        .context("Missing category")?;
    v["isArchive"] = json!(v["isArchive"] != true);
    Ok(())
}
pub(super) fn forget(p: &mut Project, filter: &Filter) -> Result<()> {
    let (kind, key) = match filter {
        Filter::Category(k) => {
            ensure!(
                !p.shows.iter().any(|s| category(s) == k)
                    && !doc(p)["shows"]
                        .as_object()
                        .into_iter()
                        .flat_map(|m| m.values())
                        .any(|s| s["category"] == k.as_str()),
                "Only empty categories can be removed"
            );
            ("categories", k)
        }
        Filter::Smart(k) => ("gpuiSmartCategories", k),
        _ => anyhow::bail!("Choose a category"),
    };
    table(p, kind)?
        .remove(key)
        .context("Category no longer exists")?;
    Ok(())
}

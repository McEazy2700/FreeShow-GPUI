//! Per-profile global groups. Changes update the operator palette and the
//! presentation index, never a saved show, active output, or undo history.
mod index;
mod panel;
#[cfg(test)]
mod tests;

use crate::{
    Context, Desk, Field, Show, Window, field, home,
    locale::tr,
    show::{color, id, save, string},
    value,
};
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::{cell::RefCell, collections::HashSet, io::Read, path::Path};

const MAX_GROUPS: usize = 128;
const MAX_BYTES: u64 = 256 * 1024;
const PRESETS: [(&str, &'static str, &str, Option<char>); 8] = [
    ("break", "Break", "#f5255e", None),
    ("bridge", "Bridge", "#f52598", Some('B')),
    ("chorus", "Chorus", "#f525d2", Some('C')),
    ("intro", "Intro", "#d525f5", None),
    ("outro", "Outro", "#a525f5", None),
    ("pre_chorus", "Pre Chorus", "#8825f5", None),
    ("tag", "Tag", "#7525f5", None),
    ("verse", "Verse", "#5825f5", Some('V')),
];

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub(crate) struct Group {
    pub(crate) id: String,
    // Only unrenamed defaults use the language dictionary.
    name: Option<String>,
    color: String,
    shortcut: Option<char>,
    template: Option<String>,
}
impl Group {
    pub(crate) fn label(&self) -> String {
        self.name.clone().unwrap_or_else(|| {
            PRESETS
                .iter()
                .find(|p| p.0 == self.id)
                .map_or_else(|| self.id.clone(), |p| tr(p.1).to_string())
        })
    }
    pub(crate) fn rgb(&self) -> u32 {
        color(&self.color, 0xffffff)
    }
    fn bind(&self, slide: &mut serde_json::Value) {
        slide["globalGroup"] = json!(self.id);
        slide["color"] = json!(self.color);
    }
    fn append(&self, show: &mut Show) -> Result<String> {
        ensure!(
            show.data["locked"] != true && show.data["layouts"][show.layout()]["locked"] != true,
            "This layout is locked"
        );
        show.append(&self.label(), "");
        let key = string(&show.order().last().context("Missing group")?["id"]).to_owned();
        self.bind(&mut show.data["slides"][&key]);
        Ok(key)
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq, Debug)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rules {
    pub(crate) groups: Vec<Group>,
    numbers: bool,
    preview: bool,
}
impl Default for Rules {
    fn default() -> Self {
        Self {
            groups: PRESETS
                .into_iter()
                .map(|(id, _, color, shortcut)| Group {
                    id: id.into(),
                    name: None,
                    color: color.into(),
                    shortcut,
                    template: None,
                })
                .collect(),
            numbers: true,
            preview: false,
        }
    }
}

fn shortcut(text: &str) -> Result<Option<char>> {
    let text = text.trim();
    if text.is_empty() {
        return Ok(None);
    }
    let mut uppercase = text.chars().flat_map(char::to_uppercase);
    let key = uppercase.next().context("Missing key")?;
    ensure!(
        text.chars().count() == 1
            && key.is_alphabetic()
            && uppercase.next().is_none()
            && key.to_lowercase().count() == 1,
        "Enter one letter or leave the shortcut empty"
    );
    Ok(Some(key))
}
impl Rules {
    fn check(&self) -> Result<()> {
        ensure!(
            self.groups.len() <= MAX_GROUPS,
            "At most {MAX_GROUPS} global groups"
        );
        let mut ids = HashSet::new();
        let mut names = HashSet::new();
        let mut keys = HashSet::new();
        for g in &self.groups {
            ensure!(
                !g.id.is_empty()
                    && g.id.len() <= 64
                    && g.id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
                    && ids.insert(&g.id),
                "Invalid or duplicate group ID"
            );
            ensure!(
                g.name.is_some() || PRESETS.iter().any(|p| p.0 == g.id),
                "Unrecognized default group"
            );
            // Validate against the untranslated ID spelling so a change of
            // app language cannot invalidate a previously saved profile.
            let name = g.name.clone().unwrap_or_else(|| g.id.replace('_', " "));
            ensure!(
                !name.is_empty()
                    && name.trim() == name
                    && name.len() <= 96
                    && name != "."
                    && !name.starts_with('#')
                    && !name.contains(['[', ']', '\\'])
                    && !name.chars().any(char::is_control),
                "Enter a name of up to 96 bytes without brackets, backslashes, or an initial #"
            );
            ensure!(
                names.insert(name.to_lowercase()),
                "That group name is already used"
            );
            ensure!(
                g.color.len() == 7
                    && g.color.starts_with('#')
                    && g.color[1..].bytes().all(|b| b.is_ascii_hexdigit()),
                "Enter a color such as #f5255e"
            );
            if let Some(c) = g.shortcut {
                ensure!(
                    shortcut(&c.to_string())? == Some(c) && keys.insert(c.to_lowercase().next()),
                    "That group shortcut is already used or invalid"
                );
            }
            if let Some(t) = &g.template {
                ensure!(
                    !t.is_empty() && t.len() <= 256 && !t.chars().any(char::is_control),
                    "Invalid template ID"
                );
            }
        }
        Ok(())
    }
    fn reorder(&mut self, from: usize, down: bool) -> Result<()> {
        let to = if down {
            from.checked_add(1)
        } else {
            from.checked_sub(1)
        }
        .context("Cannot move group")?;
        ensure!(
            from < self.groups.len() && to < self.groups.len(),
            "Cannot move group"
        );
        self.groups.swap(from, to);
        Ok(())
    }
    // Snapshot translated names before Quick Edit goes to a worker thread.
    pub(crate) fn localized(&self) -> Self {
        let mut result = self.clone();
        for g in &mut result.groups {
            g.name = Some(g.label());
        }
        result
    }
    pub(crate) fn bind_new(&self, show: &mut Show, old: Option<&Show>) -> Result<()> {
        let mut by_name = std::collections::HashMap::new();
        for g in &self.groups {
            // A language switch can make a custom label equal a default.
            // In that case leave the entered label local rather than guessing.
            by_name
                .entry(g.label().to_lowercase())
                .and_modify(|v| *v = None)
                .or_insert(Some(g));
        }
        let mut changed = false;
        for &i in &show.groups {
            let id = &show.cues[i].id;
            if old.is_some_and(|s| s.data["slides"].get(id).is_some()) {
                continue;
            }
            let slide = &mut show.data["slides"][id];
            if let Some(Some(group)) = by_name.get(&string(&slide["group"]).to_lowercase()) {
                group.bind(slide);
                changed = true;
            }
        }
        if changed {
            show.compile()?;
        }
        Ok(())
    }
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    let Some(file) = crate::profiles::read_preference(path)? else {
        return Ok(None);
    };
    let mut buf = vec![];
    file.take(MAX_BYTES + 1).read_to_end(&mut buf)?;
    ensure!(
        buf.len() as u64 <= MAX_BYTES,
        "Group preferences are too large"
    );
    Ok(Some(buf))
}
#[derive(Default)]
pub(crate) struct State {
    pub(crate) rules: Rules,
    snapshot: Option<Vec<u8>>,
    error: Option<String>,
    form: Option<Form>,
    confirm: Option<Confirm>,
    cache: RefCell<index::Index>,
}
impl State {
    pub(crate) fn load() -> Self {
        Self::from_path(&home().join("groups.json"))
    }
    fn from_path(path: &Path) -> Self {
        let result = (|| -> Result<Self> {
            let Some(bytes) = read(path)? else {
                return Ok(Self::default());
            };
            let rules: Rules = serde_json::from_slice(&bytes)?;
            rules.check()?;
            Ok(Self {
                rules,
                snapshot: Some(bytes),
                ..Default::default()
            })
        })();
        result.unwrap_or_else(|e| Self {error:Some(format!("Using defaults. Group preferences are read-only until groups.json is repaired and the app restarts. {e}")), ..Default::default()})
    }
    fn publish(&mut self, path: &Path, candidate: Rules) -> Result<()> {
        ensure!(self.error.is_none(), "Group preferences are read-only");
        candidate.check()?;
        let bytes = serde_json::to_vec(&candidate)?;
        ensure!(bytes.len() as u64 <= MAX_BYTES, "Too many groups");
        ensure!(
            read(path)? == self.snapshot,
            "Group settings have changed on disk. Restart to reload them."
        );
        save(path, &bytes)?;
        self.rules = candidate;
        self.snapshot = Some(bytes);
        self.form = None;
        self.confirm = None;
        self.invalidate();
        Ok(())
    }
    pub(crate) fn invalidate(&self) {
        self.cache.replace(Default::default());
    }
}

struct Form {
    index: Option<usize>,
    name: Field,
    color: Field,
    key: Field,
    template: Option<String>,
}
#[derive(Clone, Debug)]
pub(crate) enum Confirm {
    Delete(usize),
    Reset,
}
#[derive(Clone, Debug)]
pub(crate) enum Action {
    Edit(Option<usize>),
    Save,
    Template(Option<String>),
    Color(&'static str),
    Cancel,
    Move(usize, bool),
    Numbers,
    Preview,
    Ask(Confirm),
    Confirm,
}
impl Desk {
    pub(crate) fn open_groups(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.groups.confirm = None;
        self.open_templates(w, cx);
    }
    pub(crate) fn append_group(
        &mut self,
        show: &mut Show,
        id: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let group = self
            .groups
            .rules
            .groups
            .iter()
            .find(|g| g.id == id)
            .context("Missing group")?
            .clone();
        let key = group.append(show)?;
        if let Some(t) = group.template {
            self.open_templates(w, cx);
            show.compile()?;
            *show = self.templates.apply_group(&t, show, &key)?;
        }
        Ok(())
    }
    pub(crate) fn group_action(
        &mut self,
        a: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(self.page == "Groups", "Open Manage groups first");
        let mut next = self.groups.rules.clone();
        match a {
            Action::Edit(index) => {
                let original = index
                    .map(|i| next.groups.get(i).context("Missing group"))
                    .transpose()?;
                self.groups.form = Some(Form {
                    index,
                    name: field(
                        &original.map(Group::label).unwrap_or_default(),
                        "Group name",
                        1,
                        w,
                        cx,
                    ),
                    color: field(
                        original.map_or("#ffffff", |g| g.color.as_str()),
                        "#RRGGBB",
                        1,
                        w,
                        cx,
                    ),
                    key: field(
                        &original
                            .and_then(|g| g.shortcut)
                            .map(|k| k.to_string())
                            .unwrap_or_default(),
                        "Shortcut",
                        1,
                        w,
                        cx,
                    ),
                    template: original.and_then(|g| g.template.clone()),
                });
                return Ok(());
            }
            Action::Color(hex) => {
                let form = self.groups.form.as_ref().context("Select a group")?;
                form.color.update(cx, |f, cx| f.set_value(hex, w, cx));
                return Ok(());
            }
            Action::Template(id) => {
                self.groups
                    .form
                    .as_mut()
                    .context("Select a group")?
                    .template = id;
                return Ok(());
            }
            Action::Cancel => {
                self.groups.confirm = None;
                self.groups.form = None;
                return Ok(());
            }
            Action::Save => {
                let form = self.groups.form.as_ref().context("Select a group")?;
                let label = value(&form.name, cx).trim().to_owned();
                ensure!(
                    !next
                        .groups
                        .iter()
                        .enumerate()
                        .any(|(i, g)| Some(i) != form.index
                            && g.label().to_lowercase() == label.to_lowercase()),
                    "That group name is already used"
                );
                let group = if let Some(i) = form.index {
                    next.groups.get_mut(i).context("Missing group")?
                } else {
                    next.groups.push(Group {
                        id: id(),
                        name: Some(label.clone()),
                        color: String::new(),
                        shortcut: None,
                        template: None,
                    });
                    next.groups.last_mut().unwrap()
                };
                if label != group.label() {
                    group.name = Some(label);
                }
                group.color = value(&form.color, cx).trim().to_ascii_lowercase();
                group.shortcut = shortcut(&value(&form.key, cx))?;
                group.template.clone_from(&form.template);
            }
            Action::Move(i, down) => next.reorder(i, down)?,
            Action::Numbers => next.numbers = !next.numbers,
            Action::Preview => next.preview = !next.preview,
            Action::Ask(c) => {
                self.groups.confirm = Some(c);
                return Ok(());
            }
            Action::Confirm => match self
                .groups
                .confirm
                .as_ref()
                .context("Confirm this change first")?
            {
                Confirm::Reset => {
                    next = Rules {
                        preview: next.preview,
                        ..Default::default()
                    }
                }
                Confirm::Delete(i) => {
                    ensure!(*i < next.groups.len(), "Missing group");
                    next.groups.remove(*i);
                }
            },
        }
        self.groups.publish(&home().join("groups.json"), next)?;
        self.status = "Group settings saved".into();
        Ok(())
    }
}

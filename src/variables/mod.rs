//! Project variables are persisted with the project and edited through the
//! standard undo history. Imported actions only run through the reviewed
//! action deck. A variable's text is data, never executable source.
mod form;
mod local;
mod model;
mod panel;
mod reveal;
#[cfg(test)]
mod tests;
mod trigger;

use crate::{Desk, Field, Project, V, field, id, json, string, value};
use anyhow::{Context as _, Result, ensure};
use form::{Edit, Form};
use gpui::{App, ClipboardItem, Context, Window};
use model::{Kind, protected, replace, store};
use std::sync::Arc;
pub(crate) use trigger::{arguments, describe, validate_action};

pub(crate) fn linked_item(item: &V) -> Option<V> {
    if item["type"] != "variable" {
        return None;
    }
    let key = item["variable"]["id"]
        .as_str()
        .or(item["variableId"].as_str())?;
    if key.is_empty()
        || key.len() > 230
        || key.contains(['{', '}', '|', '?'])
        || key.chars().any(char::is_control)
    {
        return None;
    }
    let mut derived = item.clone();
    let style = string(&item["lines"][0]["text"][0]["style"]);
    derived["lines"] = json!([{"align":string(&item["lines"][0]["align"]),"text":[{"style":style,"value":format!("{{#var:{key}}}")}]}]);
    Some(derived)
}
#[derive(Clone, Debug)]
pub(crate) enum Action {
    New(Kind),
    Edit(String),
    Save,
    Cancel,
    Change(Edit),
    Copy(String),
    Duplicate(String),
    Protect(String),
    Delete(String),
    Trigger(String, &'static str),
    Find,
    Clear,
    Page(usize),
    LogPage(usize),
    History(String),
}
pub(super) struct Panel {
    draws: Vec<reveal::Reveal>,
    query: Field,
    filter: String,
    page: usize,
    form: Option<Form>,
    confirm: Option<(String, &'static str, V)>,
    history: Option<(String, usize)>,
}
impl Panel {
    pub(super) fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self {
            draws: vec![],
            query: field("", "Find by name or tag", 1, w, cx),
            filter: String::new(),
            page: 0,
            form: None,
            confirm: None,
            history: None,
        }
    }
    pub(super) fn close(&mut self) {
        self.form = None;
        self.confirm = None;
        self.history = None;
    }
}
impl Desk {
    fn install_variables(&mut self, p: Project) {
        self.checkpoint();
        self.selection.project = p;
        self.writer.enqueue(self.project());
        self.sync_variable_source();
    }
    pub(crate) fn trigger_variable(&mut self, data: &V) -> Result<()> {
        ensure!(!self.locked, "Unlock output to change variables");
        let (key, before) = trigger::locate(self.project(), data)?;
        let drawing =
            before["type"] == "random_number" && matches!(trigger::action(data), "randomize" | "");
        ensure!(
            !drawing || self.variables.reveal(before).is_none(),
            "Wait for this draw to finish"
        );
        let next = trigger::change(before, data, |s| self.dynamic_text(s))?;
        if next != *before {
            let reveal = (drawing && next["animate"] == true)
                .then(|| reveal::Reveal::new(key, before, &next, std::time::Instant::now()));
            let p = replace(self.project(), key, Some(before), Some(next), false)?;
            if before["type"] == "random_number" {
                let id = key.to_owned();
                self.variables.draws.retain(|d| d.key != id);
                self.variables.draws.extend(reveal);
            }
            self.install_variables(p);
        }
        Ok(())
    }
    pub(crate) fn variable_action(
        &mut self,
        a: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Action::*;
        ensure!(self.drawer == "Variables", "Open Variables first");
        let confirm = self.variables.confirm.take();
        let lookup = |key: &str| {
            store(self.project())
                .get(key)
                .context("Variable no longer exists")
        };
        match a {
            Find => {
                self.variables.filter = value(&self.variables.query, cx).trim().to_lowercase();
                self.variables.page = 0;
            }
            Clear => {
                self.variables.filter.clear();
                self.variables.page = 0;
                self.variables
                    .query
                    .update(cx, |f, cx| f.set_value("", w, cx));
            }
            Page(page) => self.variables.page = page,
            LogPage(n) => {
                if let Some((_, p)) = &mut self.variables.history {
                    *p = n;
                }
            }
            History(key) => self.variables.history = Some((key, 0)),
            Cancel => self.variables.close(),
            Copy(key) => {
                let v = lookup(&key)?;
                let name = model::normalized(string(&v["name"]));
                let token = if Kind::read(v)? == Kind::Rows {
                    format!(
                        "{{${name}__{}}}",
                        model::normalized(string(&v["textSetKeys"][0]))
                    )
                } else {
                    format!("{{${name}}}")
                };
                cx.write_to_clipboard(ClipboardItem::new_string(token.clone()));
                self.status = format!("Copied {token}");
            }
            _ if self.locked => anyhow::bail!("Unlock output to change variables"),
            New(kind) => {
                self.variables.form = Some(Form::new(id(), kind.blank(), true, w, cx)?);
            }
            Edit(ref key) | Duplicate(ref key) => {
                let mut v = lookup(key)?.clone();
                let copy = matches!(a, Duplicate(_));
                ensure!(!protected(&v), "Variable is protected");
                let target = if copy {
                    let k = id();
                    v["name"] = json!(format!("{} copy", string(&v["name"])));
                    if v.get("id").is_some() {
                        v["id"] = json!(k);
                    }
                    k
                } else {
                    key.clone()
                };
                self.variables.form = Some(Form::new(target, v, copy, w, cx)?);
            }
            Change(edit) => self
                .variables
                .form
                .as_mut()
                .context("Open an editor first")?
                .edit(edit, w, cx)?,
            Save => {
                let f = self
                    .variables
                    .form
                    .as_ref()
                    .context("Open an editor first")?;
                let v = f.save(cx)?;
                let name = model::normalized(string(&v["name"]));
                let p = replace(self.project(), &f.key, f.old.as_ref(), Some(v), false)?;
                self.install_variables(p);
                self.variables.close();
                self.variables.filter.clear();
                self.variables
                    .query
                    .update(cx, |f, cx| f.set_value("", w, cx));
                self.variables.page = 0;
                self.status = format!("Saved {{${name}}}");
            }
            Trigger(key, op) => self.trigger_variable(&json!({"id":key,"key":op}))?,
            Protect(ref key) | Delete(ref key) => {
                let old = lookup(key)?;
                let delete = matches!(a, Delete(_));
                ensure!(!model::has_lock(old), "This variable is read-only");
                let unlock = old["gpuiProtected"] == true;
                ensure!(!delete || !unlock, "Unlock this variable before deleting");
                let verb = if delete { "Delete" } else { "Unlock" };
                if (delete || unlock)
                    && !confirm
                        .is_some_and(|(id, op, before)| id == *key && op == verb && before == *old)
                {
                    self.variables.confirm = Some((key.clone(), verb, old.clone()));
                    return Ok(());
                }
                let next = (!delete).then(|| {
                    let mut v = old.clone();
                    v["gpuiProtected"] = json!(!unlock);
                    v
                });
                let p = replace(self.project(), key, Some(old), next, unlock)?;
                self.install_variables(p);
            }
        }
        Ok(())
    }
}

use crate::{Desk, Field, Project, V, field, id, json, string, value};
use anyhow::{Context as _, Result, ensure};
use gpui::{App, Context, Window};
use std::sync::Arc;

pub(super) fn store(project: &Project) -> &V {
    project
        .interchange_data
        .as_deref()
        .map(|v| &v["manifest"]["interactions"])
        .unwrap_or(&V::Null)
}
pub(super) fn update(
    project: &Project,
    key: &str,
    old: Option<&V>,
    doc: Option<V>,
) -> Result<Project> {
    ensure!(
        !key.is_empty() && key.len() <= 256,
        "Invalid interaction ID"
    );
    ensure!(
        store(project).get(key) == old,
        "Interaction changed. Open it again."
    );
    if let Some(old) = old {
        ensure!(
            old["locked"] != true && old["readOnly"] != true,
            "Interaction is locked"
        );
    }
    if let Some(next) = &doc {
        ensure!(
            serde_json::to_vec(next)?.len() <= 512 * 1024,
            "Interaction exceeds 512 KiB"
        );
        super::model::Game::new(next)?;
    }
    let mut out = project.clone();
    let v = Arc::make_mut(
        out.interchange_data
            .get_or_insert_with(|| Arc::new(json!({}))),
    );
    ensure!(v.is_object(), "Invalid project metadata");
    if v["manifest"].is_null() {
        v["manifest"] = json!({"project":{"id":id(),"created":chrono::Utc::now().timestamp_millis(),"parent":"/"},"parentFolder":""});
    }
    let m = &mut v["manifest"];
    let meta = &m["project"];
    ensure!(
        meta.is_object() && meta["readOnly"] != true && meta["locked"] != true,
        "Invalid or locked project"
    );
    if m["interactions"].is_null() {
        m["interactions"] = json!({});
    }
    let map = m["interactions"]
        .as_object_mut()
        .context("Invalid interaction library")?;
    if let Some(mut next) = doc {
        ensure!(
            old.is_some() || map.len() < 128,
            "Up to 128 interactions per project"
        );
        if let Some(fields) = next.as_object_mut() {
            // A project export must never acquire credentials from the session.
            fields.remove("lastConnection");
        }
        map.insert(key.into(), next);
    } else {
        map.remove(key);
    }
    ensure!(
        serde_json::to_vec(map)?.len() <= 4 * 1024 * 1024,
        "Interactions exceed 4 MiB"
    );
    Ok(out)
}
pub(super) fn kind(ty: usize) -> (&'static str, &'static str) {
    match ty {
        0 => ("multi_choice", "buttons"),
        1 => ("multi_choice", "checkbox"),
        2 => ("text", "input"),
        3 => ("number", "input"),
        _ => ("heading", "none"),
    }
}
fn text(v: &V) -> String {
    match v {
        V::Number(n) => n.to_string(),
        _ => string(v).to_owned(),
    }
}
fn choices(lines: &str) -> Result<Vec<V>> {
    let mut out = vec![];
    for line in lines.lines().map(str::trim).filter(|s| !s.is_empty()) {
        ensure!(out.len() < 32, "Use up to 32 choices");
        let answer = line.starts_with('*');
        let name = line.trim_start_matches('*').trim();
        ensure!(
            !name.is_empty() && !out.iter().any(|v: &V| v["value"] == name),
            "Choices must be different and nonempty"
        );
        out.push(json!({"value":name,"isAnswer":answer}));
    }
    ensure!(
        out.len() >= 2,
        "Enter at least two choices on separate lines"
    );
    Ok(out)
}
pub(super) struct Draft {
    pub key: String,
    pub old: Option<V>,
    pub doc: V,
    pub index: usize,
    pub title: Field,
    pub prompt: Field,
    pub options: Field,
    pub answer: Field,
    pub time: Field,
    pub ty: usize,
    pub score: usize,
    pub points: Field,
    pub reveal: Field,
    pub next: Field,
    pub names: usize,
    pub simultaneous: bool,
    pub advanced: bool,
}
impl Draft {
    pub fn open(
        key: String,
        old: Option<V>,
        w: &mut Window,
        cx: &mut Context<Desk>,
    ) -> Result<Self> {
        let doc=old.clone().unwrap_or_else(||json!({"name":"","options":{},"inputs":[{"type":"multi_choice","inputType":"buttons","question":""}]}));
        ensure!(
            doc["inputs"]
                .as_array()
                .is_some_and(|v| !v.is_empty() && v.len() <= 128)
                && (doc["options"].is_object() || doc["options"].is_null()),
            "Invalid interaction"
        );
        let score = match string(&doc["options"]["scoreSystem"]) {
            "falloff" => 1,
            "speed" => 2,
            _ => 0,
        };
        Ok(Self {
            points: field(&text(&doc["options"]["scorePoints"]), "Default", 1, w, cx),
            reveal: field(&text(&doc["options"]["timeUntilNext"]), "Manual", 1, w, cx),
            next: field(&text(&doc["options"]["maxTimeAnswer"]), "Manual", 1, w, cx),
            names: if doc["options"]["requireName"] != false {
                0
            } else if doc["options"]["randomNames"] == true {
                2
            } else {
                1
            },
            advanced: false,
            simultaneous: doc["options"]["allAtOnce"] == true,
            title: field(string(&doc["name"]), "Interaction name", 1, w, cx),
            time: field(&text(&doc["options"]["maxTime"]), "Seconds", 1, w, cx),
            key,
            old,
            doc,
            index: 0,
            score,
            prompt: field("", "Question or heading", 2, w, cx),
            options: field("", "One choice per line", 4, w, cx),
            answer: field("", "Optional correct answer", 1, w, cx),
            ty: 0,
        }
        .load(0, w, cx))
    }
    pub fn load(mut self, index: usize, w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let input = &self.doc["inputs"][index];
        self.index = index;
        self.ty = match string(&input["type"]) {
            "text" => 2,
            "number" => 3,
            "heading" => 4,
            _ if input["inputType"] == "checkbox" => 1,
            _ => 0,
        };
        self.prompt = field(string(&input["question"]), "Question or heading", 2, w, cx);
        let options = input["options"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|o| {
                format!(
                    "{}{}",
                    if o["isAnswer"] == true { "*" } else { "" },
                    string(&o["value"])
                )
            })
            .collect::<Vec<_>>()
            .join("\n");
        self.options = field(&options, "One choice per line", 4, w, cx);
        self.answer = field(&text(&input["answer"]), "Optional correct answer", 1, w, cx);
        self
    }
    pub fn apply(&mut self, cx: &App) -> Result<()> {
        let title = value(&self.title, cx);
        let prompt = value(&self.prompt, cx);
        ensure!(
            !title.trim().is_empty() && !prompt.trim().is_empty(),
            "Enter a name and a prompt"
        );
        let seconds = value(&self.time, cx);
        let limit = if seconds.trim().is_empty() {
            0
        } else {
            seconds
                .trim()
                .parse::<u64>()
                .ok()
                .filter(|s| *s <= 86400)
                .context("Enter a time from 0 to 86400 seconds")?
        };
        let (kind, mode) = kind(self.ty);
        let old = &self.doc["inputs"][self.index];
        let mut input = if old["type"] == kind && old.is_object() {
            old.clone()
        } else {
            json!({})
        };
        input["type"] = json!(kind);
        if input["inputType"].is_null()
            || old["inputType"] == "checkbox" && self.ty == 0
            || self.ty == 1
        {
            input["inputType"] = json!(mode);
        }
        input["question"] = json!(prompt.trim());
        if self.ty < 2 {
            let mut rows = choices(&value(&self.options, cx))?;
            if self.ty == 0 {
                ensure!(
                    rows.iter().filter(|v| v["isAnswer"] == true).count() <= 1,
                    "Use checkboxes for multiple correct answers"
                );
            }
            for row in &mut rows {
                if let Some(original) = old["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|v| v["value"] == row["value"])
                {
                    let mut full = original.clone();
                    full["isAnswer"] = row["isAnswer"].clone();
                    *row = full;
                }
            }
            input["options"] = V::Array(rows);
        } else if self.ty < 4 {
            let answer = value(&self.answer, cx);
            if answer.trim().is_empty() {
                input.as_object_mut().unwrap().remove("answer");
            } else if self.ty == 3 {
                input["answer"] = json!(
                    answer
                        .trim()
                        .parse::<f64>()
                        .ok()
                        .filter(|x| x.is_finite())
                        .context("Enter a finite number")?
                );
            } else {
                input["answer"] = json!(answer.trim());
            }
        }
        let mut options = self.doc["options"].clone();
        options["allAtOnce"] = json!(self.simultaneous);
        options["randomNames"] = json!(self.names == 2);
        options["requireName"] = json!(self.names == 0);
        for (key, f, bound) in [
            ("scorePoints", &self.points, 1_000_000),
            ("timeUntilNext", &self.reveal, 86400),
            ("maxTimeAnswer", &self.next, 86400),
        ] {
            let v = value(f, cx);
            if v.trim().is_empty() {
                options.as_object_mut().unwrap().remove(key);
            } else {
                options[key] = json!(
                    v.trim()
                        .parse::<u64>()
                        .ok()
                        .filter(|n| *n <= bound)
                        .with_context(|| format!("Enter a whole number up to {bound} for {key}"))?
                );
            }
        }
        self.doc["options"] = options;
        self.doc["name"] = json!(title.trim());
        self.doc["options"]["maxTime"] = json!(limit);
        self.doc["options"]["scoreSystem"] = json!(["incremental", "falloff", "speed"][self.score]);
        self.doc["inputs"][self.index] = input;
        Ok(())
    }
}

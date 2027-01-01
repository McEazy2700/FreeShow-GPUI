//! Private editor. Input controls never write through to a running output.
use super::*;
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Edit {
    New,
    Open(bool),
    Delete,
    Import,
    Pick(usize),
    Export,
    Cancel,
    Save,
    Preview,
    Undo,
    Redo,
    Item(usize),
    Visible,
    Move(bool),
    Duplicate,
    Remove,
    Add(String),
    Canvas,
    Layers,
    Picker,
    Under,
    Flag(String),
    Side,
}
#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Canvas,
    Layers,
    Picker,
}
#[derive(Clone)]
struct State {
    doc: V,
    i: usize,
}
impl State {
    fn items(&self) -> &[V] {
        self.doc["items"].as_array().unwrap()
    }
    fn mutate(&mut self, edit: Edit) -> Result<()> {
        if edit == Edit::Under {
            self.doc["placeUnderSlide"] = json!(self.doc["placeUnderSlide"] != true);
            return Ok(());
        }
        let list = self.doc["items"]
            .as_array_mut()
            .context("Choose effect layers")?;
        if let Edit::Add(name) = edit {
            ensure!(list.len() < catalog::MAX_LAYERS, "Use up to 24 layers");
            self.i = list.len();
            list.push(catalog::new_item(&name)?);
            return Ok(());
        }
        let i = self.i;
        ensure!(i < list.len(), "Add a layer");
        match edit {
            Edit::Item(index) => {
                ensure!(index < list.len(), "Unknown layer");
                self.i = index;
            }
            Edit::Visible => list[i]["hidden"] = json!(list[i]["hidden"] != true),
            Edit::Flag(key) => {
                ensure!(
                    catalog::ITEMS[string(&list[i]["type"])][&key].is_boolean(),
                    "Unknown flag"
                );
                list[i][&key] = json!(list[i][&key] != true);
            }
            Edit::Side => {
                ensure!(list[i]["type"] == "wave", "Choose a wave");
                list[i]["side"] = json!(match string(&list[i]["side"]) {
                    "top" => "right",
                    "right" => "bottom",
                    "bottom" => "left",
                    _ => "top",
                });
            }
            Edit::Move(up) => {
                self.i = if up {
                    (i + 1).min(list.len() - 1)
                } else {
                    i.saturating_sub(1)
                };
                list.swap(i, self.i);
            }
            Edit::Duplicate => {
                ensure!(list.len() < catalog::MAX_LAYERS, "Use up to 24 layers");
                list.insert(i + 1, list[i].clone());
                self.i += 1;
            }
            Edit::Remove => {
                list.remove(i);
                self.i = i.min(list.len().saturating_sub(1));
            }
            _ => anyhow::bail!("Choose a layer operation"),
        }
        Ok(())
    }
}
pub(super) struct Draft {
    pub(super) key: Option<String>,
    state: State,
    before: Vec<State>,
    after: Vec<State>,
    tab: Tab,
    pub(super) sample: Running,
    fields: Vec<(String, Field)>,
}
fn push(stack: &mut Vec<State>, state: State) {
    if stack.len() >= 24 {
        stack.remove(0);
    }
    stack.push(state);
}
fn label(k: &str) -> &str {
    match k {
        "displayDuration" => "Seconds",
        "gpuiSpeed" => "Speed",
        "opacity" => "Opacity (0–1)",
        "colors" | "colorStops" => "Colors (hex, space separated)",
        "background" => "Background",
        "name" => "Name",
        "x" => "X (0–1)",
        "y" => "Y (0–1)",
        "mesh_gradient" => "Mesh gradient",
        "lens_flare" => "Lens flare",
        _ => k,
    }
}
fn text(v: &V) -> String {
    match v {
        V::String(s) => s.clone(),
        V::Array(list) => list.iter().map(string).collect::<Vec<_>>().join(" "),
        _ => v.to_string(),
    }
}
fn input_value(k: &str, kind: &V, s: String) -> Result<V> {
    let v = s.trim();
    if kind.is_number() {
        if k == "displayDuration" {
            return Ok(json!(
                v.parse::<u32>()
                    .context("Use whole seconds or zero for continuous playback")?
            ));
        }
        let n = v
            .parse::<f64>()
            .with_context(|| format!("Check {}", label(k)))?;
        ensure!(n.is_finite(), "Invalid {k}");
        if n.fract() == 0. && n.abs() <= 1_000_000. {
            Ok(json!(n as i64))
        } else {
            Ok(json!(n))
        }
    } else if kind.is_array() {
        if s == text(kind) {
            return Ok(kind.clone());
        }
        Ok(json!(v.split_whitespace().collect::<Vec<_>>()))
    } else {
        Ok(json!(v))
    }
}
impl Draft {
    pub(super) fn new(
        mut doc: V,
        key: Option<String>,
        w: &mut Window,
        cx: &mut Context<Desk>,
    ) -> Result<Self> {
        let spec = catalog::parse("preview", &doc)?;
        let sample = Running {
            params: spec.defaults,
            spec,
            since: Instant::now(),
        };
        let object = doc.as_object_mut().context("Expected an effect")?;
        object.remove("isDefault");
        object.remove("id");
        for (k, v) in [
            ("displayDuration", json!(0)),
            ("opacity", json!(1)),
            ("gpuiSpeed", json!(1)),
            ("background", json!("")),
        ] {
            object.entry(k).or_insert(v);
        }
        for item in doc["items"].as_array_mut().unwrap() {
            *item = catalog::layer(item)?;
        }
        let mut draft = Self {
            key,
            state: State { doc, i: 0 },
            before: vec![],
            after: vec![],
            tab: Tab::Canvas,
            sample,
            fields: vec![],
        };
        draft.fields(w, cx);
        Ok(draft)
    }
    fn fields(&mut self, w: &mut Window, cx: &mut Context<Desk>) {
        self.fields.clear();
        let mut add = |k: &str, v: &V| {
            self.fields
                .push((k.to_owned(), field(&text(v), "Value", 1, w, cx)));
        };
        match self.tab {
            Tab::Canvas => {
                for k in [
                    "name",
                    "background",
                    "opacity",
                    "gpuiSpeed",
                    "displayDuration",
                ] {
                    add(k, &self.state.doc[k])
                }
            }
            Tab::Layers => {
                if let Some(item) = self.state.items().get(self.state.i) {
                    for (k, v) in catalog::ITEMS[string(&item["type"])].as_object().unwrap() {
                        if !v.is_boolean() && k != "side" {
                            add(k, &item[k]);
                        }
                    }
                }
            }
            Tab::Picker => {}
        }
    }
    fn snapshot(&self, cx: &App) -> Result<State> {
        let mut state = self.state.clone();
        let row = if self.tab == Tab::Layers && !self.fields.is_empty() {
            &mut state.doc["items"][state.i]
        } else {
            &mut state.doc
        };
        for (k, f) in &self.fields {
            let old = &row[k];
            let s = value(f, cx);
            if s != text(old) {
                let next = input_value(k, old, s)?;
                if k == "colors" && row["type"] == "cycle" {
                    row["phases"] = catalog::palette_stops(&next)?;
                }
                row[k] = next;
            }
        }
        Ok(state)
    }
    pub(super) fn document(&self, cx: &App) -> Result<V> {
        let s = self.snapshot(cx)?;
        let spec = catalog::parse("preview", &s.doc)?;
        ensure!(
            !spec.layers.is_empty() || spec.bg.is_some(),
            "Choose a background or show one layer"
        );
        Ok(s.doc)
    }
    pub(super) fn change(
        &mut self,
        edit: Edit,
        w: &mut Window,
        cx: &mut Context<Desk>,
    ) -> Result<()> {
        let mut tab = self.tab;
        let mut next = if edit == Edit::Undo || edit == Edit::Redo {
            let (src, dst) = if edit == Edit::Undo {
                (&mut self.before, &mut self.after)
            } else {
                (&mut self.after, &mut self.before)
            };
            let prior = src.pop().context("No more changes")?;
            push(dst, self.state.clone());
            prior
        } else {
            let mut next = self.snapshot(cx)?;
            match edit {
                Edit::Canvas => tab = Tab::Canvas,
                Edit::Picker => tab = Tab::Picker,
                Edit::Layers => tab = Tab::Layers,
                Edit::Preview => {}
                Edit::Under => next.mutate(edit.clone())?,
                _ => {
                    next.mutate(edit.clone())?;
                    tab = Tab::Layers;
                }
            }
            next
        };
        if next.items().is_empty() && tab == Tab::Layers {
            tab = Tab::Picker;
            next.i = 0;
        }
        let spec = catalog::parse("preview", &next.doc)?;
        if self.state.doc != next.doc && !matches!(edit, Edit::Undo | Edit::Redo) {
            push(&mut self.before, self.state.clone());
            self.after.clear();
        }
        self.sample = Running {
            params: spec.defaults,
            spec,
            since: if matches!(edit, Edit::Preview | Edit::Add(_)) {
                Instant::now()
            } else {
                self.sample.since
            },
        };
        self.state = next;
        self.tab = tab;
        self.fields(w, cx);
        Ok(())
    }
    pub(super) fn panel(&self, cx: &Context<Desk>) -> (Div, Div) {
        let button = |s: &str, edit: Edit| {
            ui::button(cx, "", s.to_owned(), Effect(Action::Edit(edit))).px_1()
        };
        let selected =
            |s: &str, edit, active| button(s, edit).when(active, |b| b.bg(theme::chrome(0x8d2560)));
        let head = row()
            .id("fx-edit-toolbar")
            .w_full()
            .overflow_x_scroll()
            .gap_1()
            .child(ui::button(cx, "stop", "Stop effect", Effect(Action::Clear)))
            .child(selected("Canvas", Edit::Canvas, self.tab == Tab::Canvas))
            .child(selected("Layers", Edit::Layers, self.tab == Tab::Layers))
            .child(selected("+ Layer", Edit::Picker, self.tab == Tab::Picker))
            .child(button("Preview", Edit::Preview))
            .child(button("Undo", Edit::Undo))
            .child(button("Redo", Edit::Redo))
            .child(button("Cancel", Edit::Cancel))
            .child(
                button(
                    if self.key.is_some() {
                        "Save changes"
                    } else {
                        "Save new effect"
                    },
                    Edit::Save,
                )
                .bg(theme::chrome(0x8d2560)),
            );
        let preview = div()
            .relative()
            .overflow_hidden()
            .w(px(176.))
            .h(px(99.))
            .flex_none()
            .bg(rgb(0xc0c18))
            .child(render::paint(self.sample.clone()));
        let strip = || row().flex_wrap().flex_none().gap_1();
        let mut details = col().min_w_0().flex_1().gap_1().text_sm();
        match self.tab {
            Tab::Canvas => {
                details=details.child(strip().child(button(if self.sample.params.under{"Under slide"}else{"Over slide"},Edit::Under))
                    .child("Private preview • 0 s plays continuously • Clear background with an empty field"));
            }
            Tab::Layers => {
                details = details.child(strip().children(
                    self.state.items().iter().enumerate().rev().map(|(i, v)| {
                        selected(
                            &format!(
                                "{} {}{}",
                                i + 1,
                                label(string(&v["type"])),
                                if v["hidden"] == true { " (hidden)" } else { "" }
                            ),
                            Edit::Item(i),
                            i == self.state.i,
                        )
                    }),
                ));
                if let Some(i) = self.state.items().get(self.state.i) {
                    let mut tools = strip()
                        .child(button(
                            if i["hidden"] == true { "Show" } else { "Hide" },
                            Edit::Visible,
                        ))
                        .child(button("Raise", Edit::Move(true)))
                        .child(button("Lower", Edit::Move(false)))
                        .child(button("Duplicate", Edit::Duplicate))
                        .child(button("Remove", Edit::Remove));
                    for (k, v) in catalog::ITEMS[string(&i["type"])].as_object().unwrap() {
                        if v.is_boolean() {
                            tools = tools.child(button(
                                &format!("{} {}", label(k), if i[k] == true { "✓" } else { "–" }),
                                Edit::Flag(k.clone()),
                            ));
                        }
                        if k == "side" {
                            tools = tools
                                .child(button(&format!("Side • {}", string(&i[k])), Edit::Side));
                        }
                    }
                    details = details.child(tools);
                }
            }
            Tab::Picker => {
                details = details.child(
                    strip().children(
                        catalog::ITEMS
                            .keys()
                            .map(|k| button(label(k), Edit::Add(k.clone()))),
                    ),
                );
            }
        }
        if !self.fields.is_empty() {
            details = details.child(strip().children(self.fields.iter().map(|(k, f)| {
                let width = match k.as_str() {
                    "colors" | "colorStops" | "background" => 300.,
                    "name" | "color" | "color_1" | "color_2" | "windowColor" => 186.,
                    _ => 116.,
                };
                col()
                    .w(px(width))
                    .child(label(k).to_string())
                    .child(Input::new(f))
            })));
        }
        (
            row().w_full().child(head),
            row()
                .items_start()
                .flex_none()
                .w_full()
                .gap_2()
                .child(preview)
                .child(details),
        )
    }
}

#[cfg(test)]
impl Desk {
    pub(super) fn exercise_effect_editor(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        use self::Edit::{
            Add, Delete, Duplicate, Move, New, Open, Redo, Save, Side, Undo, Visible,
        };
        let invoke = |d: &mut Desk, a: Edit, w: &mut Window, cx: &mut Context<Desk>| {
            d.effect_action(Action::Edit(a), w, cx).unwrap()
        };
        let write = |d: &mut Desk, k: &str, s: &str, w: &mut Window, cx: &mut Context<Desk>| {
            let f = &d
                .effects
                .draft
                .as_ref()
                .unwrap()
                .fields
                .iter()
                .find(|p| p.0 == k)
                .unwrap()
                .1;
            f.update(cx, |f, cx| f.set_value(s.to_owned(), w, cx));
        };
        invoke(self, New, w, cx);
        write(self, "name", "Starlight", w, cx);
        write(self, "background", "#010922", w, cx);
        write(self, "displayDuration", "12", w, cx);
        invoke(self, Add("wave".into()), w, cx);
        write(self, "speed", "2.5", w, cx);
        invoke(self, Side, w, cx);
        invoke(self, Move(false), w, cx);
        invoke(self, Duplicate, w, cx);
        invoke(self, Visible, w, cx);
        let doc = self.effects.draft.as_ref().unwrap().document(cx).unwrap();
        assert_eq!(doc["items"][0]["type"], "wave");
        assert_eq!(doc["items"][0]["speed"], 2.5);
        assert_eq!(doc["items"][1]["hidden"], true);
        invoke(self, Undo, w, cx);
        assert_ne!(
            self.effects.draft.as_ref().unwrap().state.doc["items"][1]["hidden"],
            true
        );
        invoke(self, Redo, w, cx);
        assert_eq!(self.effects.draft.as_ref().unwrap().state.doc, doc);
        invoke(self, Save, w, cx);
        assert!(self.screen.effect.is_none());
        let id = self.effects.audition.as_ref().unwrap().spec.id.clone();
        let saved = Panel::default().library;
        assert_eq!(saved[&id], doc);
        self.api_effect(&id).unwrap();
        invoke(self, Open(false), w, cx);
        write(self, "name", "Second edition", w, cx);
        invoke(self, Save, w, cx);
        assert_eq!(
            self.effects.audition.as_ref().unwrap().spec.name,
            "Second edition"
        );
        assert_eq!(self.screen.effect.as_ref().unwrap().spec.name, "Starlight");
        invoke(self, Delete, w, cx);
        assert!(self.effects.library.contains_key(&id));
        invoke(self, Delete, w, cx);
        assert!(!self.effects.library.contains_key(&id));
        assert!(self.screen.effect.is_some());
        self.effect_action(Action::Clear, w, cx).unwrap();
    }
}

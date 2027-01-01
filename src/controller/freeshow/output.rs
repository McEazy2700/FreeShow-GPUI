//! Text-only projection of the remote host's first active output. Never
//! compile a remote show or pass data to a media, path or HTML handler.
use super::super::{Action, State};
use crate::remote::navigator::Entry;
use anyhow::Result;
use serde_json::{Value as V, json};
use std::sync::Arc;

const SLIDES: usize = 5000;
const TEXT: usize = 8192;
#[derive(PartialEq)]
struct Slide {
    text: String,
    group: String,
    parent: usize,
    disabled: bool,
}
#[derive(PartialEq)]
struct Layout {
    id: String,
    layout: String,
    title: String,
    slides: Vec<Slide>,
}

fn object_id(v: &V) -> Option<&str> {
    let id = v.as_str()?;
    ((1..=128).contains(&id.len())
        && id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-')))
    .then_some(id)
}
fn label(s: &V) -> String {
    s.as_str()
        .unwrap_or_default()
        .chars()
        .take(64)
        .filter(|c| !c.is_control())
        .collect()
}
fn array(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn append(out: &mut String, text: &str, budget: &mut usize) -> Option<()> {
    let n = (TEXT - out.len()).min(text.len());
    let mut end = n;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    *budget = budget.checked_sub(end + 1)?;
    out.push_str(&text[..end]);
    Some(())
}
// Charge the work as well as the output bytes. A single complex slide can
// occur many times even in a small JSON message.
fn text(items: &V, budget: &mut usize) -> Option<String> {
    let mut out = String::new();
    for item in array(items) {
        *budget = budget.checked_sub(1)?;
        if item["hidden"] == true
            || item["disabled"] == true
            || !matches!(item["type"].as_str(), None | Some("" | "text"))
        {
            continue;
        }
        let style = item["style"].as_str().unwrap_or_default();
        *budget = budget.checked_sub(style.len())?;
        if style
            .split(';')
            .filter_map(|s| s.split_once(':'))
            .any(|(k, v)| {
                matches!(
                    (k.trim(), v.trim()),
                    ("display", "none") | ("visibility", "hidden")
                )
            })
        {
            continue;
        }
        for line in array(&item["lines"]) {
            if !out.is_empty() {
                append(&mut out, "\n", budget)?;
            }
            *budget = budget.checked_sub(1)?;
            for run in array(&line["text"]) {
                append(&mut out, run["value"].as_str().unwrap_or_default(), budget)?;
                if out.len() >= TEXT - 3 {
                    return Some(out);
                }
            }
        }
    }
    Some(out)
}
impl Layout {
    fn read(show: &V, layout: &V) -> Option<Self> {
        let id = object_id(&show["id"]).filter(|id| *id != "temp")?;
        let layout = if layout.is_null() {
            object_id(&show["settings"]["activeLayout"])?
        } else {
            object_id(layout)?
        };
        let rows = show["layouts"][layout]["slides"].as_array()?;
        if !(1..=SLIDES).contains(&rows.len()) {
            return None;
        }
        let mut budget = 2 * 1024 * 1024;
        let mut slides = Vec::with_capacity(rows.len());
        for row in rows {
            let key = object_id(&row["id"])?;
            let base = &show["slides"][key];
            let children = &base["children"];
            if !base.is_object()
                || !(children.is_null() || children.is_array())
                || !(row["children"].is_null() || row["children"].is_object())
            {
                return None;
            }
            let parent = slides.len();
            let group = match base["group"].as_str() {
                None | Some("" | ".") => label(&base["globalGroup"]).replace('_', " "),
                _ => label(&base["group"]),
            };
            let mut add = |slide: &V, disabled: bool| -> Option<()> {
                if slides.len() >= SLIDES || !slide.is_object() {
                    return None;
                }
                slides.push(Slide {
                    text: text(&slide["items"], &mut budget)?,
                    group: group.clone(),
                    parent,
                    disabled,
                });
                Some(())
            };
            let disabled = row["disabled"] == true;
            add(base, disabled)?;
            for child in array(children) {
                let child = object_id(child).or_else(|| object_id(&child[0]))?;
                add(
                    &show["slides"][child],
                    disabled || row["children"][child]["disabled"] == true,
                )?;
            }
        }
        Some(Self {
            id: id.into(),
            layout: layout.into(),
            title: label(&show["name"]),
            slides,
        })
    }
    fn entries(&self) -> Vec<Entry> {
        self.slides
            .iter()
            .enumerate()
            .filter(|(_, s)| !s.disabled)
            .map(|(index, slide)| {
                let short: String = slide.text.chars().take(56).collect();
                let short = short.split_whitespace().collect::<Vec<_>>().join(" ");
                let caption = if short.is_empty() {
                    slide.group.clone()
                } else if slide.group.is_empty() {
                    short
                } else {
                    format!("{} • {short}", slide.group)
                };
                Entry { index, caption }
            })
            .collect()
    }
}
#[derive(Default)]
pub(super) struct Output {
    pub(super) state: State,
    layout: Option<Layout>,
    generation: u64,
}
impl Output {
    fn clear(&mut self) {
        self.layout = None;
        self.state = State {
            locked: self.state.locked,
            ..State::default()
        };
    }
    fn position(&mut self, index: usize) {
        if self.layout.is_none() {
            self.clear();
        }
        self.state.slide = Some(index + 1);
        let Some(layout) = &self.layout else { return };
        let Some(slide) = layout.slides.get(index) else {
            self.clear();
            self.state.slide = Some(index + 1);
            return;
        };
        let next = layout.slides[index + 1..].iter().find(|s| !s.disabled);
        self.state.current = Some(slide.text.clone());
        self.state.group = Some(slide.group.clone());
        self.state.next = next.map(|s| s.text.clone());
        self.state.next_group = next.map(|s| s.group.clone());
    }
    pub(super) fn update(&mut self, channel: &str, data: &V) -> Result<bool> {
        if !matches!(channel, "OUT" | "OUT_DATA" | "API:get_output") {
            return Ok(false);
        }
        if let Some(v) = data.get("locked") {
            self.state.locked = v.as_bool().unwrap_or(true);
        }
        let out = if channel == "OUT" {
            data
        } else {
            &data["slide"]
        };
        if out["id"] == "temp" {
            self.clear();
            let mut budget = TEXT * 4;
            self.state.current = text(&out["tempItems"], &mut budget);
            self.state.next = text(&out["nextSlides"][0], &mut budget).filter(|s| !s.is_empty());
            self.state.slide = Some(1);
            return Ok(true);
        }
        if channel == "OUT" && data.is_null() {
            return Ok(false);
        }
        let number = if channel == "OUT" {
            &out["slide"]
        } else {
            &out["index"]
        };
        if number.is_null() {
            self.clear();
            return Ok(true);
        }
        let Some(index) = number
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|&n| n < 20_000)
        else {
            anyhow::bail!("Invalid remote slide number")
        };
        if channel == "OUT" && !data["show"].is_null() {
            let show = Layout::read(&data["show"], &data["layout"]);
            if self.layout != show {
                self.clear();
                if let Some(layout) = show {
                    self.generation = self.generation.wrapping_add(1);
                    self.state.entries = Arc::new(layout.entries());
                    self.state.navigator = Some(self.generation);
                    self.state.timer = layout.title.chars().take(20).collect();
                    self.layout = Some(layout);
                }
            }
        } else if let Some(layout) = &self.layout {
            // OUT may omit the unchanged show. OUT_DATA refers to an
            // explicit show. Never combine stale captions with a new ID.
            if (channel != "OUT" && object_id(&out["id"]) != Some(layout.id.as_str()))
                || (!out["layout"].is_null()
                    && object_id(&out["layout"]) != Some(layout.layout.as_str()))
            {
                self.clear();
            }
        }
        self.position(index);
        Ok(true)
    }
    pub(super) fn command(
        &self,
        action: Action,
        revision: Option<u64>,
    ) -> Option<(&'static str, V)> {
        if self.state.locked || revision != self.state.navigator {
            return None;
        }
        match action {
            Action::Next => return Some(("API:next_slide", V::Null)),
            Action::Previous => return Some(("API:previous_slide", V::Null)),
            Action::Clear => return Some(("API:clear_all", V::Null)),
            _ => {}
        }
        let layout = self.layout.as_ref()?;
        let index = match action {
            Action::Take(v, index) if Some(v) == revision => index,
            Action::First => self.state.entries.first()?.index,
            Action::Last => self.state.entries.last()?.index,
            Action::NextGroup | Action::PreviousGroup => {
                let parent = layout.slides.get(self.state.slide?.checked_sub(1)?)?.parent;
                let target = layout.slides.iter().filter(|s| !s.disabled);
                let next = if action == Action::NextGroup {
                    target.map(|s| s.parent).find(|&idx| idx > parent)?
                } else {
                    target.map(|s| s.parent).rev().find(|&idx| idx < parent)?
                };
                layout
                    .slides
                    .iter()
                    .position(|s| s.parent == next && !s.disabled)?
            }
            _ => return None,
        };
        if layout.slides.get(index)?.disabled {
            return None;
        }
        Some((
            "OUT",
            json!({"id":layout.id,"layout":layout.layout,"index":index}),
        ))
    }
}

//! Frozen FreeShow item definitions, resolved into short-lived visual state.
//! No schedule actions, file access or timer controls run during rendering.
mod agenda;
mod edit;
mod progress;
mod render;
#[cfg(test)]
mod tests;
mod timer;

use crate::{Cue, Desk, Layer, Show, V, string, widget::Widget};
pub(crate) use agenda::{EventRow, Window};
use chrono::{DateTime, Local};
pub(crate) use edit::{Change, Inputs, write};
use std::sync::Arc;
pub(crate) use timer::Reading;

#[derive(Clone, Debug)]
pub(crate) struct Indicator {
    kind: &'static str,
    options: Arc<V>,
    face: Face,
    caption: String,
}
#[derive(Clone, Debug)]
enum Face {
    Text(Option<u32>),
    Bar(f32, Option<u32>),
    Circle(f32, bool),
    Agenda(Vec<EventRow>),
    Strip(Vec<(String, bool)>, u32),
}
pub(super) struct Frame<'a> {
    pub show: &'a Show,
    pub index: usize,
    pub item: usize,
    pub project_index: usize,
    pub project: Option<&'a [Arc<Show>]>,
    pub manifest: &'a V,
    pub now: DateTime<Local>,
    pub desk: Option<&'a Desk>,
}
pub(crate) fn from_layer(layer: &Layer) -> Option<&Indicator> {
    if let Some(Widget::Indicator(v)) = layer.widget.as_deref() {
        Some(v)
    } else {
        None
    }
}
pub(crate) fn present(c: &Cue) -> bool {
    c.layers.iter().any(|l| from_layer(l).is_some())
}
pub(crate) fn needs_project(c: &Cue) -> bool {
    c.layers
        .iter()
        .filter_map(from_layer)
        .any(|i| i.kind == "slide_tracker" && i.options["type"] == "project")
}
pub(crate) fn stage_text(l: &Layer) -> Option<&str> {
    from_layer(l)
        .map(|v| v.caption.as_str())
        .or_else(|| crate::table::plain(l))
}
impl Indicator {
    pub(crate) fn read(v: &V) -> Option<Self> {
        let (kind, key, caption) = match string(&v["type"]) {
            "timer" => ("timer", "timer", "00:00"),
            "slide_tracker" => ("slide_tracker", "tracker", ""),
            "events" => ("events", "events", ""),
            _ => return None,
        };
        let mut options = if v[key].is_null() {
            crate::json!({})
        } else {
            v[key].clone()
        };
        if !options.is_object() || serde_json::to_vec(&options).ok()?.len() > 32768 {
            return None;
        }
        if kind == "timer" && string(&options["id"]).is_empty() && v["timerId"].is_string() {
            options["id"] = v["timerId"].clone();
        }
        Some(Self {
            kind,
            options: Arc::new(options),
            face: Face::Text(None),
            caption: caption.into(),
        })
    }
    pub(crate) fn ticks(&self) -> bool {
        self.kind != "slide_tracker"
    }
    pub(crate) fn resolve(
        &self,
        frame: Frame<'_>,
        expand: impl FnMut(&str) -> String,
    ) -> Arc<Widget> {
        let (face, caption) = match self.kind {
            "timer" => timer::resolve(&self.options, &frame, expand),
            "events" => agenda::resolve(&self.options, &frame),
            _ => progress::resolve(&self.options, &frame),
        };
        Arc::new(Widget::Indicator(Self {
            kind: self.kind,
            options: self.options.clone(),
            face,
            caption,
        }))
    }
}

impl Desk {
    pub(crate) fn indicator_preview(&self, preview: &mut Cue) {
        if !present(preview) {
            return;
        }
        let index = self.selection.cue;
        if let Some(source) =
            crate::dynamic::Source::new(self.project(), self.selection.show, index, false)
        {
            let resolved = source.resolve(index, Local::now(), Some(self));
            for layer in Arc::make_mut(&mut preview.layers) {
                if from_layer(layer).is_some()
                    && let Some(l) = resolved.layers.iter().find(|l| l.item == layer.item)
                {
                    layer.widget = l.widget.clone();
                }
            }
        }
    }
}

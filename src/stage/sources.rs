use super::layout::{Item, Kind, Layout};
use crate::{Cue, Desk, Layer, Project, Show, string};
use std::{collections::HashMap, sync::Arc};

/// Offsets count enabled slides, including child cues. A failed lookup blanks
/// the box instead of repeating the current slide at the end of a show.
pub(super) fn index(show: &Show, cursor: usize, offset: i16) -> Option<usize> {
    if offset == 0 {
        return show.cues.get(cursor).map(|_| cursor);
    }
    let mut i = cursor;
    let mut remaining = offset.unsigned_abs();
    while remaining > 0 {
        i = i.checked_add_signed(offset.signum() as isize)?;
        if !show.cues.get(i)?.disabled {
            remaining -= 1;
        }
    }
    Some(i)
}

fn trim(layer: &mut Layer, n: usize, previous: bool) {
    let total = layer.text.split('\n').count();
    if total <= n || n == 0 {
        return;
    }
    let split = if previous { total - n } else { n };
    let Some((at, _)) = layer.text.match_indices('\n').nth(split - 1) else {
        return;
    };
    let range = if previous {
        0..at + 1
    } else {
        at..layer.text.len()
    };
    (layer.text, layer.rich) = layer
        .rich
        .substitute(&layer.text, &[(range, String::new())]);
    if let Some(sheet) = &mut layer.chords {
        let lines = &mut Arc::make_mut(sheet).0;
        if previous {
            lines.drain(..split.min(lines.len()));
        } else {
            lines.truncate(n);
        }
    }
}

pub(super) fn prepare(cue: &Arc<Cue>, show: Option<&Show>, item: &Item) -> Arc<Cue> {
    if !matches!(item.kind, Kind::Current | Kind::Next) {
        return cue.clone();
    }
    let o = &item.options;
    let allowed = |l: &&Layer| {
        let bindings =
            show.and_then(|s| s.data["slides"][&cue.id]["items"][l.item]["bindings"].as_array());
        bindings.is_none_or(|a| a.is_empty() || a.iter().any(|v| v == "stage"))
    };
    let mut selected: Vec<_> = cue
        .layers
        .iter()
        .filter(allowed)
        .filter(|l| o.keep_style || crate::indicators::stage_text(l).is_some())
        .collect();
    if !o.keep_style && (!o.invert || o.number > 0) {
        selected.reverse();
    }
    if o.number > 0 {
        selected = selected
            .get(o.number as usize - 1)
            .copied()
            .into_iter()
            .collect();
    }
    if !o.keep_style && o.number == 0 {
        selected.retain(|l| crate::indicators::stage_text(l).is_some_and(|s| !s.is_empty()));
    }
    let limit = if item.offset() == 0 {
        0
    } else {
        o.lines as usize
    };
    if limit == 0
        && !crate::indicators::present(cue)
        && selected.len() == cue.layers.len()
        && selected
            .iter()
            .zip(cue.layers.iter())
            .all(|(a, b)| std::ptr::eq(*a, b))
    {
        return cue.clone();
    }
    let mut layers = Vec::with_capacity(selected.len());
    let mut left = limit;
    let reverse = item.offset() < 0;
    if reverse {
        selected.reverse();
    }
    for original in selected {
        if limit > 0 && left == 0 && !o.keep_style {
            break;
        }
        let mut layer = original.clone();
        if limit > 0 && layer.editable {
            trim(&mut layer, if o.keep_style { limit } else { left }, reverse);
            left = left.saturating_sub(layer.text.split('\n').count());
        }
        layers.push(layer);
    }
    if reverse {
        layers.reverse();
    }
    let mut copy = (**cue).clone();
    copy.text = layers
        .iter()
        .filter_map(crate::indicators::stage_text)
        .collect::<Vec<_>>()
        .join("\n")
        .into();
    copy.layers = Arc::new(layers);
    Arc::new(copy)
}

pub(super) struct Strip {
    pub items: Vec<(String, bool)>,
}
fn clip(s: &str) -> String {
    s.chars().take(64).collect()
}
impl Strip {
    pub fn groups(show: &Show, pos: usize, item: &Item) -> Self {
        let child = item.options.tracker["childProgress"] == true;
        let short = item.options.tracker["oneLetter"] == true;
        let mut items = vec![];
        let mut parent = pos;
        while parent > 0 && show.cues.get(parent).is_some_and(|c| c.child) {
            parent -= 1;
        }
        // Only materialize labels near the active group. Child cues and
        // disabled parents do not consume a place in the ribbon.
        let visible = |i: &usize| {
            let c = &show.cues[*i];
            !c.child && !c.disabled && !c.group.starts_with('~')
        };
        let cursor = parent.min(show.cues.len());
        let mut prior = (0..cursor)
            .rev()
            .filter(visible)
            .take(31)
            .collect::<Vec<_>>();
        prior.reverse();
        for i in prior
            .into_iter()
            .chain((cursor..show.cues.len()).filter(visible).take(31))
        {
            let c = &show.cues[i];
            let mut text = if short {
                c.group
                    .chars()
                    .next()
                    .unwrap_or('—')
                    .to_uppercase()
                    .to_string()
            } else {
                clip(&c.group)
            };
            if text.is_empty() {
                text.push('—');
            }
            if i == parent && child && (i != pos || show.cues.get(i + 1).is_some_and(|c| c.child)) {
                text.push_str(&format!(".{}", pos - i + 1));
            }
            items.push((text, i == parent));
        }
        Self::bounded(items)
    }
    fn project(project: &Project, show: &Show, item: &Item) -> Self {
        let key = string(&item.options.tracker["projectMetadata"]);
        let n = project
            .shows
            .iter()
            .position(|s| s.key == show.key)
            .unwrap_or(0);
        let start = n
            .saturating_sub(15)
            .min(project.shows.len().saturating_sub(31));
        let items = project
            .shows
            .iter()
            .skip(start)
            .take(31)
            .map(|s| {
                let name = if matches!(key, "" | "name") {
                    clip(s.name())
                } else {
                    let data = s.data["quickAccess"]["metadata"]
                        .get(key)
                        .unwrap_or(&s.data["meta"][key]);
                    if data.is_number() {
                        data.to_string()
                    } else {
                        clip(string(data))
                    }
                };
                (
                    if name.is_empty() { "—".into() } else { name },
                    s.key == show.key,
                )
            })
            .collect();
        Self::bounded(items)
    }
    fn bounded(mut items: Vec<(String, bool)>) -> Self {
        // Avoid building thousands of GPUI elements on every video frame.
        let n = items.iter().position(|it| it.1).unwrap_or(0);
        let start = n.saturating_sub(15).min(items.len().saturating_sub(31));
        items.drain(..start);
        items.truncate(31);
        Self { items }
    }
}

#[derive(Default)]
pub(super) struct Sources {
    pub cues: HashMap<usize, Arc<Cue>>,
    pub strips: HashMap<usize, Strip>,
    pub clocks: HashMap<usize, Arc<crate::widget::Widget>>,
}
impl Sources {
    pub fn new(d: &Desk, layout: &Layout, show: Option<&Show>) -> Self {
        let mut prepared = Self::default();
        let s = &d.screen;
        let pos = s.position.as_ref().map_or(0, |p| p.1);
        let mut slides = HashMap::from([(0, s.current.clone()), (1, s.next.clone())]);
        let now = chrono::Local::now();
        for (i, item) in layout
            .items
            .iter()
            .enumerate()
            .filter(|(_, item)| item.visible)
        {
            if matches!(
                item.kind,
                Kind::Current | Kind::Next | Kind::Notes | Kind::NextNotes
            ) {
                let offset = item.offset();
                let cue = slides.entry(offset).or_insert_with(|| {
                    let show = show?;
                    let n = index(show, pos, offset)?;
                    Some(match &s.dynamic {
                        Some(source) => source.resolve(n, now, Some(d)),
                        None => show.cues[n].clone(),
                    })
                });
                if let Some(c) = cue {
                    prepared.cues.insert(i, prepare(c, show, item));
                }
            } else if item.kind == Kind::Clock && !item.options.clock.is_null() {
                if let Some(widget) = crate::widget::Widget::read(
                    &serde_json::json!({"type":"clock","clock":item.options.clock}),
                ) {
                    prepared.clocks.insert(i, widget);
                }
            } else if item.kind == Kind::Position
                && let Some(show) = show
            {
                let strip = match item.options.tracker_name() {
                    "Groups" => Strip::groups(show, pos, item),
                    "Project" => Strip::project(d.project(), show, item),
                    _ => continue,
                };
                prepared.strips.insert(i, strip);
            }
        }
        prepared
    }
}

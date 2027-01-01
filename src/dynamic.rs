//! Dynamic text always starts with the frozen, unexpanded cue. Replacing a
//! range preserves its rich text runs. Input never opens files or URLs.
mod calendar;
mod clock;
pub(crate) use clock::duration;
mod fields;
mod scripture;
#[cfg(test)]
mod tests;
mod variables;

use crate::{Cue, Desk, Project, Show, V, string};
use chrono::{DateTime, Local};
use std::{ops::Range, sync::Arc};
const LIMIT: usize = 65536;
const TOKENS: usize = 256;

#[derive(Clone)]
pub struct Source {
    show: Arc<Show>,
    index: usize,
    next: Option<usize>,
    project_index: usize,
    project_name: String,
    context: Option<Arc<fields::ProjectInfo>>,
    metadata: Option<Arc<V>>,
    variable_data: Option<Arc<V>>,
    lookup: variables::Lookup,
    indicator_project: Option<Arc<Vec<Arc<Show>>>>,
    ticking: bool,
    current_dynamic: bool,
    next_dynamic: bool,
}
fn array(v: &V) -> &[V] {
    v.as_array().map_or(&[], Vec::as_slice)
}
fn normalized(v: &str) -> String {
    v.split_whitespace()
        .collect::<Vec<_>>()
        .join("_")
        .to_lowercase()
}
fn scalar(v: &V) -> String {
    match v {
        V::String(s) if s.len() <= LIMIT => s.clone(),
        V::Number(n) => n.to_string(),
        V::Bool(b) => b.to_string(),
        V::Array(a) => join(a.iter().filter_map(V::as_str), ", "),
        _ => String::new(),
    }
}
fn join<'a>(items: impl IntoIterator<Item = &'a str>, divider: &str) -> String {
    let mut s = String::new();
    for item in items {
        if item.is_empty() {
            continue;
        }
        if s.len() + item.len() + divider.len() > LIMIT {
            break;
        }
        if !s.is_empty() {
            s.push_str(divider);
        }
        s.push_str(item);
    }
    s
}
fn needs_context(text: &str) -> bool {
    [
        "{project_",
        "{show_name+",
        "{show_name-",
        "{show_name_next",
        "{$",
        "{variable_",
        "{#var:",
    ]
    .iter()
    .any(|k| text.contains(k))
}
fn ticking(text: &str) -> bool {
    [
        "{time_",
        "{timer_",
        "{video_",
        "{audio_",
        "{stream_",
        "{project_section",
        "{log_song_usage",
        "{active_",
        "{output",
        "{stage_output",
        "{$",
        "{variable_",
        "{#var:",
    ]
    .iter()
    .any(|k| text.contains(k))
}
fn chart_tokens(cue: &Cue) -> impl Iterator<Item = &str> {
    cue.layers.iter().filter_map(|l| match l.widget.as_deref() {
        Some(crate::widget::Widget::Chart(chart)) => chart.tokens.as_deref(),
        _ => None,
    })
}
/// A single visible range uses one clock reading and one snapshot of the
/// service order. Its borrowed project prevents reuse across project edits.
pub(crate) struct Grid<'a> {
    project: &'a Project,
    show: usize,
    context: Option<Arc<fields::ProjectInfo>>,
    indicators: Option<Arc<Vec<Arc<Show>>>>,
    lookup: Option<variables::Lookup>,
    now: Option<DateTime<Local>>,
}
impl<'a> Grid<'a> {
    pub(crate) fn new(project: &'a Project, show: usize) -> Self {
        Self {
            project,
            show,
            context: None,
            indicators: None,
            lookup: None,
            now: None,
        }
    }
    pub(crate) fn resolve(&mut self, n: usize, desk: Option<&Desk>) -> Option<Arc<Cue>> {
        let source = Source::prepare(self, n, false)?;
        let now = *self.now.get_or_insert_with(Local::now);
        Some(source.resolver(n, now, desk).cue(&source.show.cues[n]))
    }
}
impl Source {
    pub(crate) fn live_show(&self) -> &Show {
        &self.show
    }
    pub fn new(p: &Project, i: usize, n: usize, with_next: bool) -> Option<Self> {
        let mut source = Self::prepare(&mut Grid::new(p, i), n, with_next)?;
        // Even a plain slide may later acquire an overlay or a stage label
        // that references another show or section. Freeze its context here,
        // never derive it from a different, privately selected project.
        if with_next && source.context.is_none() {
            source.context = Some(Arc::new(fields::ProjectInfo::new(p, i)));
        }
        Some(source)
    }
    fn prepare(grid: &mut Grid<'_>, n: usize, with_next: bool) -> Option<Self> {
        let p = grid.project;
        let i = grid.show;
        let show = p.shows.get(i)?;
        let cue = show.cues.get(n)?;
        let next = if with_next {
            (n + 1..show.cues.len()).find(|&k| !show.cues[k].disabled)
        } else {
            None
        };
        let texts = [
            cue.text.as_str(),
            next.map_or("", |k| show.cues[k].text.as_str()),
        ];
        let more =
            || chart_tokens(cue).chain(next.into_iter().flat_map(|k| chart_tokens(&show.cues[k])));
        let current_dynamic = crate::indicators::present(cue)
            || texts[0].contains('{')
            || chart_tokens(cue).next().is_some();
        if !with_next && !current_dynamic {
            return None;
        }
        let next_dynamic = texts[1].contains('{')
            || next.is_some_and(|k| {
                crate::indicators::present(&show.cues[k])
                    || chart_tokens(&show.cues[k]).next().is_some()
            });
        let views = [Some(cue), next.map(|n| &show.cues[n])];
        let indicator_project = views
            .iter()
            .flatten()
            .any(|c| crate::indicators::needs_project(c))
            .then(|| {
                grid.indicators
                    .get_or_insert_with(|| Arc::new(p.shows.clone()))
                    .clone()
            });
        let indicators_tick = views.iter().flatten().any(|c| {
            c.layers
                .iter()
                .filter_map(crate::indicators::from_layer)
                .any(|v| v.ticks())
        });
        Some(Self {
            show: show.clone(),
            index: n,
            next,
            project_index: i,
            project_name: p.name.clone(),
            context: texts.into_iter().chain(more()).any(needs_context).then(|| {
                grid.context
                    .get_or_insert_with(|| Arc::new(fields::ProjectInfo::new(p, i)))
                    .clone()
            }),
            metadata: p.interchange_data.clone(),
            variable_data: p.interchange_data.clone(),
            lookup: grid.lookup.get_or_insert_with(Default::default).clone(),
            indicator_project,
            ticking: indicators_tick || texts.into_iter().chain(more()).any(ticking),
            current_dynamic,
            next_dynamic,
        })
    }
    fn resolver<'a>(
        &'a self,
        index: usize,
        now: DateTime<Local>,
        desk: Option<&'a Desk>,
    ) -> Resolver<'a> {
        Resolver {
            source: self,
            index,
            now,
            desk,
            external: false,
            stage_name: None,
            budget: LIMIT,
            left: TOKENS,
            variables: vec![],
            context: self.context.clone(),
        }
    }
    pub fn resolve(&self, index: usize, now: DateTime<Local>, desk: Option<&Desk>) -> Arc<Cue> {
        let original = &self.show.cues[index];
        if !original.text.contains('{')
            && chart_tokens(original).next().is_none()
            && !crate::indicators::present(original)
        {
            return original.clone();
        }
        self.resolver(index, now, desk).cue(original)
    }
}

struct Token<'a> {
    key: &'a str,
    offset: isize,
    slot: usize,
    fallback: Option<&'a str>,
}
impl<'a> Token<'a> {
    fn parse(raw: &'a str, exact: impl Fn(&str) -> bool) -> Self {
        let (mut key, fallback) = raw
            .split_once(['?', '|'])
            .map_or((raw, None), |(k, v)| (k, Some(v)));
        let mut slot = 0;
        if let Some((k, num)) = key.rsplit_once('#')
            && !num.is_empty()
            && num.bytes().all(|b| b.is_ascii_digit())
            && !exact(key)
        {
            slot = num.parse().unwrap_or(usize::MAX);
            key = k;
        }
        let mut offset = 0;
        if let Some(i) = key.rfind(['+', '-'])
            && let Ok(n) = key[i..].parse::<isize>()
            && !exact(key)
        {
            offset = n.clamp(-10000, 10000);
            key = &key[..i];
        }
        Self {
            key,
            offset,
            slot,
            fallback,
        }
    }
}
struct Resolver<'a> {
    source: &'a Source,
    index: usize,
    now: DateTime<Local>,
    desk: Option<&'a Desk>,
    external: bool,
    stage_name: Option<String>,
    budget: usize,
    left: usize,
    variables: Vec<String>,
    context: Option<Arc<fields::ProjectInfo>>,
}
impl Resolver<'_> {
    fn edits(&mut self, text: &str) -> Vec<(Range<usize>, String)> {
        let mut edits = vec![];
        let mut start = None;
        for (pos, ch) in text.char_indices() {
            if self.left == 0 {
                break;
            }
            if ch == '{' {
                start = Some(pos);
            }
            if ch != '}' {
                continue;
            }
            let Some(at) = start.take().filter(|at| pos - *at <= 256) else {
                continue;
            };
            self.left -= 1;
            let raw = &text[at + 1..pos];
            // An exact field name wins over a trailing offset or row number.
            let token = Token::parse(raw, |k| self.exact_name(k));
            let Some(mut value) = self.value(&token) else {
                continue;
            };
            if value.is_empty()
                && let Some(f) = token.fallback
            {
                value = f.to_owned();
            }
            let Some(left) = self.budget.checked_sub(value.len()) else {
                break;
            };
            self.budget = left;
            edits.push((at..pos + 1, value));
        }
        edits
    }
    fn text(&mut self, text: &str) -> String {
        if !text.contains('{') {
            return text.to_owned();
        }
        let mut value = String::new();
        let mut prev = 0;
        for (range, new) in self.edits(text) {
            value.push_str(&text[prev..range.start]);
            value.push_str(&new);
            prev = range.end;
        }
        value.push_str(&text[prev..]);
        value
    }
    fn cue(&mut self, original: &Arc<Cue>) -> Arc<Cue> {
        let mut result = original.clone();
        for (i, l) in original.layers.iter().enumerate() {
            if let Some(view) = crate::indicators::from_layer(l) {
                let source = self.source;
                let frame = crate::indicators::Frame {
                    item: l.item,
                    show: &source.show,
                    index: self.index,
                    project_index: source.project_index,
                    project: source
                        .indicator_project
                        .as_deref()
                        .map(Vec::as_slice)
                        .or_else(|| self.desk.map(|d| d.project().shows.as_slice())),
                    manifest: source
                        .metadata
                        .as_deref()
                        .map_or(&V::Null, |m| &m["manifest"]),
                    now: self.now,
                    desk: self.desk,
                };
                let widget = view.resolve(frame, |s| self.text(s));
                Arc::make_mut(&mut Arc::make_mut(&mut result).layers)[i].widget = Some(widget);
            }
            if let Some(crate::widget::Widget::Chart(chart)) = l.widget.as_deref()
                && let Some(widget) = chart.resolve(|s| self.text(s))
            {
                Arc::make_mut(&mut Arc::make_mut(&mut result).layers)[i].widget = Some(widget);
            }
            if !l.text.contains('{')
                || self.source.show.data["slides"][&original.id]["items"][l.item]["gpuiLiteral"]
                    == true
            {
                continue;
            }
            let edits = self.edits(&l.text);
            if edits.is_empty() {
                continue;
            }
            let layer = &mut Arc::make_mut(&mut Arc::make_mut(&mut result).layers)[i];
            (layer.text, layer.rich) = l.rich.substitute(&l.text, &edits);
        }
        if !Arc::ptr_eq(original, &result) {
            Arc::make_mut(&mut result).text = result
                .layers
                .iter()
                .filter_map(crate::table::plain)
                .collect::<Vec<_>>()
                .join("\n")
                .into();
        }
        result
    }
}
impl Desk {
    pub(crate) fn sync_variable_source(&mut self) {
        let Some(source) = &self.screen.dynamic else {
            return;
        };
        let current = &self.selection.project.interchange_data;
        if source.variable_data.as_ref().map(Arc::as_ptr) == current.as_ref().map(Arc::as_ptr) {
            return;
        }
        let shows = &self.selection.project.shows;
        if !shows
            .get(source.project_index)
            .is_some_and(|s| s.key == source.show.key)
            && !shows.iter().any(|s| s.key == source.show.key)
        {
            return;
        }
        let changed = source
            .variable_data
            .as_deref()
            .map(|m| &m["manifest"]["variables"])
            != current.as_deref().map(|m| &m["manifest"]["variables"]);
        let snapshot = Arc::make_mut(self.screen.dynamic.as_mut().unwrap());
        snapshot.variable_data = current.clone();
        if changed {
            snapshot.lookup = Default::default();
            self.refresh_values(false);
        }
    }
    pub(crate) fn refresh_feed_values(&mut self) {
        self.refresh_snapshots(false, true);
    }
    pub fn refresh_values(&mut self, first: bool) -> bool {
        self.refresh_snapshots(first, false)
    }
    fn refresh_snapshots(&mut self, first: bool, force: bool) -> bool {
        if first {
            self.screen.dynamic = Source::new(
                self.project(),
                self.selection.show,
                self.selection.cue,
                true,
            )
            .map(Arc::new);
        }
        let Some(source) = &self.screen.dynamic else {
            return false;
        };
        if !(source.current_dynamic || source.next_dynamic) || !first && !force && !source.ticking {
            return false;
        }
        let now = Local::now();
        let current = source.resolve(source.index, now, Some(self));
        let next = source.next.map(|i| source.resolve(i, now, Some(self)));
        self.screen.resolve(current, next);
        true
    }
    fn for_external_text<T>(&self, render: impl FnOnce(&mut Resolver<'_>) -> T) -> Option<T> {
        // Clearing the program must not expose the selected slide through a
        // stage label. Clocks and timers remain usable on a blank output.
        let fallback;
        let source = if let Some(s) = self.screen.dynamic.as_deref() {
            s
        } else {
            // No live project context is needed to display the clock.
            fallback = Source::prepare(
                &mut Grid::new(self.project(), self.selection.show),
                self.selection.cue,
                true,
            )?;
            &fallback
        };
        let mut resolver = source.resolver(source.index, Local::now(), Some(self));
        resolver.external = true;
        Some(render(&mut resolver))
    }
    pub(crate) fn stage_dynamic_text(&self, text: &str, layout: &str) -> String {
        self.for_external_text(|r| {
            r.stage_name = Some(layout.to_owned());
            r.text(text)
        })
        .unwrap_or_default()
    }
    pub(crate) fn dynamic_text(&self, text: &str) -> String {
        self.for_external_text(|r| r.text(text)).unwrap_or_default()
    }
    pub(crate) fn dynamic_overlay(&self, cue: &Arc<Cue>) -> Arc<Cue> {
        self.for_external_text(|r| r.cue(cue))
            .unwrap_or_else(|| cue.clone())
    }
}

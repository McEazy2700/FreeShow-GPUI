//! Timeline authoring and operator-only keyframe previews.
use super::{
    Arc, Cue, Desk, Project, Scope, Show, V, actions, at, id, json, sequence, string, style,
};
use anyhow::{Context, Result, ensure};
use std::{collections::BTreeSet, sync::Weak};

fn protected(row: &V, items: &V) -> bool {
    let locked = |id: usize| !crate::position::writable(&items[id]);
    row["type"] == "style"
        && row["data"]["indexes"].as_array().map_or_else(
            || locked(0),
            |v| v.iter().filter_map(V::as_u64).any(|n| locked(n as usize)),
        )
}

pub(super) fn validate_edit(p: &Project, s: usize, i: usize, scope: Scope, next: &V) -> Result<()> {
    crate::sections::writable(p)?;
    let meta = p.interchange_data.as_deref().unwrap_or(&V::Null);
    ensure!(
        crate::position::writable(&meta["manifest"]["project"]),
        "Project is read-only"
    );
    let show = p.shows.get(s).context("Show is unavailable")?;
    ensure!(
        scope != Scope::Slide || i < show.cues.len(),
        "Slide unavailable"
    );
    let timeline = scope.raw(p, s, i);
    ensure!(crate::position::writable(timeline), "Timeline is locked");
    if scope == Scope::Project {
        return Ok(());
    }
    ensure!(
        !crate::sections::locked(p, show)
            && crate::position::writable(&show.data)
            && crate::position::writable(&meta["entries"][&show.key]["entry"])
            && crate::position::writable(&show.data["layouts"][show.layout()]),
        "Show or layout is read-only"
    );
    if scope == Scope::Slide {
        let cue = show.cues.get(i).context("Slide unavailable")?;
        for repeated in show.cues.iter().filter(|c| c.id == cue.id) {
            crate::position::validate(show, repeated)?;
        }
        let items = &show.data["slides"][&cue.id]["items"];
        ensure!(
            actions(timeline)
                .iter()
                .filter(|row| protected(row, items))
                .eq(actions(next).iter().filter(|row| protected(row, items))),
            "A keyframe targets a locked layer"
        );
    }
    Ok(())
}

pub(super) fn slide_event(doc: &Show, input: &str, time: u64) -> Result<V> {
    let (index, step) = input.trim().split_once(':').unwrap_or((input.trim(), "0"));
    let i = index
        .parse::<usize>()?
        .checked_sub(1)
        .context("Slide numbers start at 1")?;
    let cue = doc
        .cues
        .get(i)
        .filter(|c| !c.disabled)
        .context("Choose an enabled slide")?;
    let line = step.parse::<usize>()?;
    let mut row = sequence::slide(doc, i, time);
    if line > 0 {
        let steps = crate::reveal::Reveal::start(cue).map_or(0, |r| r.progress().1);
        ensure!(line <= steps, "Slide has only {steps} reveal steps");
        set_line(&mut row, line);
    }
    Ok(row)
}

pub(super) fn set_line(row: &mut V, line: usize) {
    if line > 0 {
        row["data"]["line"] = json!(line);
        row["name"] = json!(format!("{} · reveal {line}", string(&row["name"])));
    }
}

pub(super) fn set_recorded_line(rows: &mut [V], id: &str, line: usize) -> Result<()> {
    let row = rows
        .iter_mut()
        .rev()
        .find(|row| row["id"] == id)
        .filter(|row| row["type"] == "slide" && row["data"].is_object())
        .context("Recorded slide unavailable")?;
    set_line(row, line);
    Ok(())
}

pub(super) fn amount(property: &str, input: &str) -> Result<f64> {
    ensure!(
        style::PROPERTIES.contains(&property),
        "Unsupported property"
    );
    let n = style::number(property, input).context("Enter a number with an appropriate unit")?;
    let valid = match property {
        "left" | "top" => (-4000.0..=4000.).contains(&n),
        "width" | "height" => (1.0..=4000.).contains(&n),
        "font-size" => (1.0..=400.).contains(&n),
        "rotate" => (-360000.0..=360000.).contains(&n),
        "opacity" => (0.0..=1.).contains(&n),
        _ => false,
    };
    ensure!(valid, "Value outside the range for {property}");
    Ok(n)
}

pub(super) fn keyframe(cue: &Cue, key: &str, targets: &str, input: &str, time: u64) -> Result<V> {
    let value = amount(key, input)?;
    let mut ids = BTreeSet::new();
    for target in targets.split(',') {
        let n = target
            .trim()
            .parse::<usize>()?
            .checked_sub(1)
            .context("Item numbers start at 1")?;
        let i = cue
            .layers
            .binary_search_by_key(&n, |l| l.item)
            .ok()
            .context("Item number unavailable")?;
        let layer = &cue.layers[i];
        if key == "rotate" {
            ensure!(
                style::rotation(layer).is_some(),
                "Rotation requires a static text or shape layer"
            );
        }
        ensure!(
            ids.insert(n) && ids.len() <= 256,
            "Use up to 256 distinct layer numbers"
        );
    }
    let name = format!(
        "{key} · {}",
        ids.iter()
            .map(|i| (i + 1).to_string())
            .collect::<Vec<_>>()
            .join(",")
    );
    Ok(
        json!({"type":"style","name":name,"time":time,"id":id(),"data":{"type":if key=="font-size"{"text"}else{"item"},"key":key,"value":value,"indexes":ids}}),
    )
}

pub(super) fn insert(rows: &mut Vec<V>, event: V) -> Result<()> {
    if event["type"] == "style" {
        let data = &event["data"];
        if let Some(old) = rows.iter_mut().rev().find(|v| {
            v["type"] == "style"
                && at(v) == at(&event)
                && v["data"]["key"] == data["key"]
                && (v["data"]["indexes"] == data["indexes"]
                    || v["data"]["indexes"].is_null() && data["indexes"] == json!([0]))
        }) {
            old["data"]["value"] = data["value"].clone();
        } else {
            rows.push(event);
        }
        style::Styles::visual(rows)?;
    } else {
        rows.push(event);
    }
    Ok(())
}

pub(super) fn clip_duration(row: &mut V, ms: u64) -> Result<()> {
    ensure!(
        matches!(string(&row["type"]), "audio" | "video")
            && ms <= sequence::MAX.saturating_sub(at(row)),
        "Choose a media duration within one day"
    );
    if ms == 0 {
        row.as_object_mut().unwrap().remove("duration");
    } else {
        row["duration"] = json!(ms as f64 / 1000.);
    }
    Ok(())
}

pub(super) struct Sample {
    source: Weak<Show>,
    index: usize,
    ms: u64,
    pub(super) cue: Arc<Cue>,
}
impl Sample {
    pub(super) fn current(&self, d: &Desk) -> bool {
        d.timeline.scope == Scope::Slide
            && self.index == d.selection.cue
            && self.ms == d.timeline.pos
            && self
                .source
                .ptr_eq(&Arc::downgrade(&d.project().shows[d.selection.show]))
    }
}

impl Desk {
    pub(super) fn sample_keyframes(&mut self) {
        self.timeline.sample = None;
        if self.timeline.scope != Scope::Slide || self.timeline.origin.is_some() {
            return;
        }
        let source = &self.project().shows[self.selection.show];
        let index = self.selection.cue;
        let ms = self.timeline.pos;
        let mut cue = source.cues[index].clone();
        if let Ok(styles) = style::Styles::visual(actions(self.track())) {
            styles.apply(&mut cue, ms, Some(&source.cues[index]));
        }
        self.timeline.sample = Some(Sample {
            source: Arc::downgrade(source),
            index,
            ms,
            cue,
        });
    }
}

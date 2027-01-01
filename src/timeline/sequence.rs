//! Convert FreeShow timeline actions into a stable, time-ordered event list.
//! Resolve references at play time. Playback visits only newly due events.
use super::{Arc, Project, Result, Show, V, ensure, id, json, string};
use anyhow::Context;
use std::path::Path;
pub const MAX: u64 = 86_400_000;
const LIMIT: usize = 10_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    Show,
    Project,
    Slide,
}
impl Scope {
    pub fn raw(self, p: &Project, s: usize, i: usize) -> &V {
        let doc = &p.shows[s];
        match self {
            Self::Show => &doc.data["layouts"][doc.layout()]["timeline"],
            Self::Project => {
                &p.interchange_data.as_deref().unwrap_or(&V::Null)["manifest"]["project"]["timeline"]
            }
            Self::Slide => &doc.data["slides"][&doc.cues[i].id]["timeline"],
        }
    }
    pub fn write(self, p: &mut Project, s: usize, i: usize, timeline: V) -> Result<()> {
        ensure!(
            actions(&timeline).len() <= LIMIT,
            "Too many timeline events"
        );
        match self {
            Self::Project => {
                let prior = p
                    .interchange_data
                    .get_or_insert_with(|| Arc::new(json!({})));
                let prior = Arc::make_mut(prior);
                ensure!(prior.is_object(), "Invalid project metadata");
                if prior["manifest"].is_null() {
                    prior["manifest"] = json!({"project":{"id":id(),"created":chrono::Utc::now().timestamp_millis(),"parent":"/"},"parentFolder":""});
                }
                ensure!(
                    prior["manifest"]["project"].is_object(),
                    "Invalid project metadata"
                );
                prior["manifest"]["project"]["timeline"] = timeline;
            }
            _ => {
                let doc = Arc::make_mut(&mut p.shows[s]);
                ensure!(doc.data["locked"] != true, "This show is locked");
                let (root, key) = if self == Self::Show {
                    ("layouts", doc.layout().to_owned())
                } else {
                    ("slides", doc.cues[i].id.clone())
                };
                ensure!(
                    doc.data[root][&key].is_object() && doc.data[root][&key]["locked"] != true,
                    "Timeline target unavailable"
                );
                doc.data[root][key]["timeline"] = timeline;
                if doc.data["timestamps"].is_null() || doc.data["timestamps"].is_object() {
                    doc.data["timestamps"]["modified"] =
                        json!(chrono::Utc::now().timestamp_millis());
                }
            }
        }
        Ok(())
    }
}
pub fn actions(t: &V) -> &[V] {
    t["actions"].as_array().map_or(&[], Vec::as_slice)
}
pub fn at(v: &V) -> u64 {
    v["time"].as_f64().unwrap_or_default().round() as u64
}
pub fn clock(ms: u64) -> String {
    format!(
        "{:02}:{:02}:{:02};{:02}",
        ms / 3600000,
        ms / 60000 % 60,
        ms / 1000 % 60,
        ms % 1000 / 10
    )
}
pub fn parse(s: &str) -> Result<u64> {
    let centiseconds = s.contains(';');
    let (main, frac) = s.trim().split_once([';', '.']).unwrap_or((s.trim(), ""));
    ensure!(
        frac.len() <= if centiseconds { 2 } else { 3 } && frac.bytes().all(|v| v.is_ascii_digit()),
        "Use HH:MM:SS;cc or seconds"
    );
    let mut parts = main.split(':').rev();
    let mut total = 0;
    for unit in [1000, 60000, 3600000] {
        let Some(v) = parts.next() else {
            break;
        };
        let n = v.parse::<u64>()?;
        ensure!(
            n <= 86400 && (parts.clone().next().is_none() || n < 60),
            "Time out of range"
        );
        total += n * unit;
    }
    if !frac.is_empty() {
        total += frac.parse::<u64>()?
            * if centiseconds {
                10
            } else {
                10u64.pow(3 - frac.len() as u32)
            };
    }
    ensure!(parts.next().is_none() && total <= MAX, "Time out of range");
    Ok(total)
}

pub fn slide(doc: &Show, index: usize, time: u64) -> V {
    let c = &doc.cues[index];
    json!({"id":id(),"time":time,"name":format!("{} • {}",index+1,c.group),"type":"slide","color":format!("#{:06x}",c.accent),"data":{"id":c.id,"index":index}})
}

#[derive(Debug, Clone, PartialEq)]
pub enum Operation {
    Slide(usize, usize, usize),
    Audio(usize),
    Video(usize),
    Command(String, V),
}
#[derive(Debug, Clone)]
pub struct Event {
    pub time: u64,
    pub op: Operation,
    pub duration: u64,
}
#[derive(Default, Debug)]
pub struct Plan {
    pub styles: super::style::Styles,
    pub events: Vec<Event>,
    marker_index: Vec<(u64, usize)>,
    pub end: u64,
    pub cursor: usize,
    pub looping: bool,
}
impl Plan {
    pub fn build(p: &Project, s: usize, i: usize, scope: Scope) -> Result<Self> {
        let raw = scope.raw(p, s, i);
        let mut plan = Self {
            looping: raw["loop"] == true,
            ..Self::default()
        };
        ensure!(actions(raw).len() <= LIMIT, "Too many timeline actions");
        plan.marker_index = actions(raw)
            .iter()
            .enumerate()
            .map(|(i, item)| (at(item), i))
            .collect();
        plan.marker_index.sort_unstable();
        if scope == Scope::Slide {
            plan.styles = super::style::Styles::build(actions(raw))?;
            plan.end = plan.styles.end().max(1000);
            return Ok(plan);
        }
        plan.compile(p, s, scope, 0, actions(raw))?;
        plan.events.sort_by_key(|e| e.time);
        ensure!(!plan.events.is_empty(), "Add an event before playing");
        plan.end = plan
            .events
            .iter()
            .map(|e| e.time + e.duration)
            .max()
            .unwrap_or(0)
            .max(1000);
        Ok(plan)
    }
    fn push(&mut self, time: u64, op: Operation, duration: u64) -> Result<()> {
        ensure!(
            self.events.len() < LIMIT && time <= MAX && duration <= MAX - time,
            "Timeline limit exceeded"
        );
        self.events.push(Event { time, op, duration });
        Ok(())
    }
    fn compile(
        &mut self,
        p: &Project,
        s: usize,
        scope: Scope,
        offset: u64,
        rows: &[V],
    ) -> Result<()> {
        ensure!(rows.len() <= LIMIT, "Too many timeline events");
        for row in rows {
            ensure!(
                row["time"]
                    .as_f64()
                    .is_some_and(|x| (0.0..=MAX as f64).contains(&x)),
                "Invalid event time"
            );
            let time = offset + at(row);
            let data = &row["data"];
            let key = string(&data["id"]);
            let kind = string(&row["type"]);
            match kind {
                "show" if scope == Scope::Project => {
                    let layout = string(&data["layoutId"]);
                    let attrs = p.interchange_data.as_deref().unwrap_or(&V::Null);
                    let n = p
                        .shows
                        .iter()
                        .position(|doc| {
                            (doc.key == key || attrs["entries"][&doc.key]["entry"]["id"] == key)
                                && (layout.is_empty() || doc.layout() == layout)
                        })
                        .context("Show or layout unavailable")?;
                    let items = actions(Scope::Show.raw(p, n, 0));
                    if items.is_empty() {
                        let first = p.shows[n]
                            .cues
                            .iter()
                            .position(|c| !c.disabled)
                            .context("Show has no enabled slides")?;
                        self.push(time, Operation::Slide(n, first, 0), 0)?;
                    } else {
                        self.compile(p, n, Scope::Show, time, items)?;
                    }
                }
                "slide" if scope == Scope::Show => {
                    let cues = &p.shows[s].cues;
                    ensure!(
                        !key.is_empty() || data["index"].is_u64(),
                        "Slide event needs a number or identifier"
                    );
                    let index = data["index"].as_u64().unwrap_or(0) as usize;
                    let pos = cues
                        .get(index)
                        .filter(|c| !c.disabled && (key.is_empty() || c.id == key))
                        .map(|_| index)
                        .or_else(|| {
                            cues.iter()
                                .enumerate()
                                .filter(|(_, c)| !c.disabled && c.id == key)
                                .min_by_key(|(i, _)| i.abs_diff(index))
                                .map(|(i, _)| i)
                        })
                        .context("Timeline refers to a disabled or missing slide")?;
                    self.push(
                        time,
                        Operation::Slide(s, pos, data["line"].as_u64().unwrap_or(0) as usize),
                        0,
                    )?;
                }
                "audio" | "video" => {
                    let list = if kind == "audio" { &p.audio } else { &p.media };
                    let path = Path::new(string(&data["path"]));
                    ensure!(
                        crate::show::local_file(path),
                        "Only local media is supported"
                    );
                    let n = list
                        .iter()
                        .position(|v| v == path)
                        .context("Import the timeline media into this project")?;
                    let duration = (row["duration"].as_f64().unwrap_or(0.) * 1000.).round() as u64;
                    self.push(
                        time,
                        if kind == "audio" {
                            Operation::Audio(n)
                        } else {
                            Operation::Video(n)
                        },
                        duration,
                    )?;
                }
                "action" => {
                    let names = data["triggers"]
                        .as_array()
                        .context("No triggers on action")?;
                    ensure!(names.len() <= 64, "Too many triggers");
                    for name in names {
                        let name = string(name);
                        ensure!(
                            COMMANDS.contains(&name),
                            "Unsupported timeline command {name}"
                        );
                        self.push(
                            time,
                            Operation::Command(name.into(), data["actionValues"][name].clone()),
                            0,
                        )?;
                    }
                }
                _ => anyhow::bail!("Unsupported timeline event {kind}"),
            }
        }
        Ok(())
    }
    pub fn visible(&self, start: u64, span: u64) -> &[(u64, usize)] {
        let a = self.marker_index.partition_point(|(t, _)| *t < start);
        let b = self
            .marker_index
            .partition_point(|(t, _)| *t < start + span);
        &self.marker_index[a..b]
    }
    pub fn due(&mut self, now: u64) -> std::ops::Range<usize> {
        let start = self.cursor;
        self.cursor += self.events[start..].partition_point(|e| e.time <= now);
        start..self.cursor
    }
    pub fn seek(&mut self, now: u64) -> Vec<usize> {
        self.cursor = self.events.partition_point(|e| e.time < now);
        let mut active = [None; 3];
        // The latest event on each track supersedes all earlier ones. Stop
        // at a global clear, or once all three tracks are accounted for.
        // Include boundary events to block stale media, but leave dispatch
        // of the actual event (and any linked actions) to due().
        let mut seen = [false; 3];
        let end = self.events.partition_point(|e| e.time <= now);
        for (n, e) in self.events[..end].iter().enumerate().rev() {
            let (slot, clear) = match &e.op {
                Operation::Slide(..) => (0, false),
                Operation::Audio(_) => (1, false),
                Operation::Video(_) => (2, false),
                Operation::Command(name, _) => match name.as_str() {
                    "clear_all" => break,
                    "clear_slide" => (0, true),
                    "clear_audio" => (1, true),
                    "clear_background" => (2, true),
                    _ => continue,
                },
            };
            if seen[slot] {
                continue;
            }
            seen[slot] = true;
            if !clear
                && n < self.cursor
                && (slot == 0 || e.duration == 0 || e.time + e.duration > now)
            {
                active[slot] = Some(n);
            }
            if seen == [true; 3] {
                break;
            }
        }
        active.into_iter().flatten().collect()
    }
}
pub const COMMANDS: &[&str] = &[
    "clear_all",
    "clear_slide",
    "clear_audio",
    "clear_background",
    "clear_overlays",
    "clear_drawing",
    "next_slide",
    "previous_slide",
    "start_timer",
    "stop_timers",
    "id_start_timer",
    "id_stop_timer",
    "id_pause_timer",
    "name_start_timer",
    "name_pause_timer",
    "index_select_overlay",
    "pause_timers",
];

//! FreeShow trigger lists are ordered arrays. A repeated trigger is keyed
//! independently in actionValues using a colon suffix. This module never
//! executes strings, opens media, or resolves operating-system commands.
use crate::{Cue, Project, Show, V, json, string};
use anyhow::{Context, Result, ensure};
use freeshow_controls::Action as A;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

pub(super) const MAX_STEPS: usize = 128;
pub(super) const MAX_ACTIONS: usize = 256;
const MAX_SECONDS: f64 = 3600.;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Arg {
    None,
    Seconds,
    Index,
    Volume,
    Name,
    Id,
}
pub(super) struct Spec(pub &'static str, pub &'static str, pub Arg);
pub(super) const TYPES: &[Spec] = &[
    Spec("wait", "Wait", Arg::Seconds),
    Spec("next_slide", "Next slide", Arg::None),
    Spec("previous_slide", "Previous slide", Arg::None),
    Spec("index_select_slide", "Take slide", Arg::Index),
    Spec("name_select_slide", "Take group by name", Arg::Name),
    Spec("next_project_item", "Next show", Arg::None),
    Spec("previous_project_item", "Previous show", Arg::None),
    Spec("index_select_project_item", "Select show", Arg::Index),
    Spec("name_select_show", "Select show by name", Arg::Name),
    Spec("id_select_show", "Select show by ID", Arg::Id),
    Spec("start_show", "Start show by ID", Arg::Id),
    Spec("index_select_overlay", "Toggle overlay", Arg::Index),
    Spec("clear_slide", "Clear slide", Arg::None),
    Spec("clear_background", "Clear background", Arg::None),
    Spec("clear_overlays", "Clear overlays", Arg::None),
    Spec("clear_audio", "Clear audio", Arg::None),
    Spec("clear_next_timer", "Clear advance timer", Arg::None),
    Spec("clear_drawing", "Clear drawing", Arg::None),
    Spec("clear_all", "Clear all", Arg::None),
    Spec("name_start_timer", "Start timer by name", Arg::Name),
    Spec("name_pause_timer", "Pause timer by name", Arg::Name),
    Spec("id_start_timer", "Start timer by ID", Arg::Id),
    Spec("id_pause_timer", "Pause timer by ID", Arg::Id),
    Spec("id_stop_timer", "Stop timer by ID", Arg::Id),
    Spec("pause_timers", "Pause timers", Arg::None),
    Spec("stop_timers", "Stop timers", Arg::None),
    Spec("toggle_playing_media", "Play or pause video", Arg::None),
    Spec("toggle_media_mute", "Mute or unmute video", Arg::None),
    Spec("toggle_media_loop", "Toggle video loop", Arg::None),
    Spec("video_seekto", "Seek video", Arg::Seconds),
    Spec("audio_seekto", "Seek audio", Arg::Seconds),
    Spec("pause_audio", "Pause audio", Arg::None),
    Spec("change_volume", "Audio volume", Arg::Volume),
    Spec("run_action", "Run named action", Arg::Id),
    Spec("change_variable", "Change variable", Arg::Name),
];
pub(super) fn spec(key: &str) -> Option<&'static Spec> {
    let base = key.split(':').next()?;
    TYPES.iter().find(|t| t.0 == base)
}
fn number(v: &V, limit: f64) -> Result<f64> {
    v.as_f64()
        .filter(|n| (0.0..=limit).contains(n))
        .context("Number out of range")
}
pub(super) fn checked(s: &str) -> Result<&str> {
    let value = s.trim();
    ensure!(
        !value.is_empty() && value.len() <= 160 && !value.chars().any(char::is_control),
        "Use 1–160 characters without control codes"
    );
    Ok(value)
}
pub(super) fn args(t: &Spec, input: &str) -> Result<V> {
    let value = input.trim();
    let seconds = || -> Result<f64> {
        let v = value.parse::<f64>().context("Enter seconds")?;
        ensure!((0.0..=MAX_SECONDS).contains(&v), "Enter 0–3600 seconds");
        Ok(v)
    };
    Ok(match t.2 {
        Arg::None => json!({}),
        Arg::Seconds if t.0 == "wait" => json!({"number":seconds()?}),
        Arg::Seconds => json!({"seconds":seconds()?}),
        Arg::Volume => {
            let n = value.parse::<u8>().context("Enter a percentage")?;
            ensure!(n <= 100, "Enter 0–100 percent");
            json!({"volume":n})
        }
        Arg::Index => {
            let n = value
                .parse::<u32>()
                .context("Enter an item number starting at 1")?;
            ensure!(
                (1..=20000).contains(&n),
                "Enter an item number from 1 to 20000"
            );
            // Stored FreeShow action values use zero-based indices.
            json!({"index":n-1})
        }
        Arg::Name if t.0 == "change_variable" => crate::variables::arguments(value)?,
        Arg::Name => json!({"value":checked(value)?}),
        Arg::Id => json!({"id":checked(value)?}),
    })
}
pub(super) fn label(key: &str, v: &V) -> String {
    let Some(t) = spec(key) else {
        return "Unsupported step • cannot run".into();
    };
    let detail = match t.2 {
        Arg::None => return t.1.into(),
        Arg::Seconds => format!(
            "{} s",
            if t.0 == "wait" {
                &v["number"]
            } else {
                &v["seconds"]
            }
            .as_f64()
            .unwrap_or_default()
        ),
        Arg::Index => format!(
            "#{}",
            v["index"].as_u64().unwrap_or_default().saturating_add(1)
        ),
        Arg::Volume => format!("{}%", v["volume"].as_f64().unwrap_or_default()),
        Arg::Name if t.0 == "change_variable" => crate::variables::describe(v),
        Arg::Name => string(&v["value"]).chars().take(160).collect(),
        Arg::Id => string(&v["id"]).chars().take(160).collect(),
    };
    let mut name = format!("{} • {detail}", t.1);
    if let Some(id) = v["showId"].as_str() {
        name.push_str(&format!(
            " • Show {}",
            id.chars().take(120).collect::<String>()
        ));
    }
    name
}
pub(super) fn entries(p: &Project) -> &V {
    p.interchange_data
        .as_deref()
        .map(|v| &v["manifest"]["actions"])
        .unwrap_or(&V::Null)
}
pub(super) fn rows<'a>(s: &'a Show, c: &Cue) -> &'a V {
    &s.options(c)["actions"]["slideActions"]
}
pub(super) fn linked(row: &V, key: &str) -> bool {
    row["triggers"]
        .as_array()
        .is_some_and(|t| t.len() == 1 && t[0] == "run_action")
        && row["actionValues"]["run_action"]["id"] == key
}
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Op {
    Wait(Duration),
    Control(A),
    Variable(V),
    Slide {
        show: Option<String>,
        layout: Option<String>,
        index: usize,
    },
}
#[derive(Clone, Debug)]
pub(super) struct Step {
    /// Canonical compiled action only. The label may include operator data.
    pub action: &'static str,
    pub label: String,
    pub op: Op,
}
fn decode(t: &Spec, v: &V) -> Result<Op> {
    let name = || checked(string(&v["value"])).map(str::to_owned);
    let id = || checked(string(&v["id"])).map(str::to_owned);
    let index = || {
        v["index"]
            .as_u64()
            .filter(|n| *n < 20000)
            .map(|n| n as usize)
            .context("Invalid item number")
    };
    let millis = |key: &str| number(&v[key], MAX_SECONDS).map(|n| (n * 1000.).round() as u64);
    let optional = |key: &str| {
        v.get(key)
            .map(|x| checked(string(x)).map(str::to_owned))
            .transpose()
    };
    let a = match t.0 {
        "change_variable" => {
            crate::variables::validate_action(v)?;
            return Ok(Op::Variable(v.clone()));
        }
        "wait" => return Ok(Op::Wait(Duration::from_millis(millis("number")?))),
        "next_slide" => A::Next,
        "previous_slide" => A::Previous,
        "index_select_slide" => {
            return Ok(Op::Slide {
                show: optional("showId")?,
                layout: optional("layoutId")?,
                index: index()?,
            });
        }
        "name_select_slide" => A::NamedSlide(name()?),
        "next_project_item" => A::NextShow,
        "previous_project_item" => A::PreviousShow,
        "index_select_project_item" => A::ProjectItem(index()?),
        "name_select_show" => A::NamedShow(name()?),
        "id_select_show" | "start_show" => A::Show {
            key: id()?,
            start: t.0 == "start_show",
        },
        "index_select_overlay" => A::Overlay(index()?),
        "clear_slide" => A::ClearSlide,
        "clear_background" => A::ClearBackground,
        "clear_overlays" => A::ClearOverlays,
        "clear_audio" => A::ClearAudio,
        "clear_next_timer" => A::ClearNextTimer,
        "clear_drawing" => A::ClearDrawing,
        "clear_all" => A::ClearAll,
        "name_start_timer" | "name_pause_timer" => A::Timer {
            action: t.0.into(),
            key: name()?,
        },
        "id_start_timer" | "id_pause_timer" | "id_stop_timer" => A::Timer {
            action: t.0.into(),
            key: id()?,
        },
        "pause_timers" => A::Timer {
            action: t.0.into(),
            key: String::new(),
        },
        "stop_timers" => A::StopTimers,
        "toggle_playing_media" => A::VideoToggle,
        "toggle_media_loop" => A::VideoLoop,
        "toggle_media_mute" => A::VideoMute,
        "video_seekto" => A::VideoSeek(millis("seconds")?),
        "audio_seekto" => A::AudioSeek(millis("seconds")?),
        "pause_audio" => A::AudioPause,
        "change_volume" if v["useDB"] != true && v.get("channelId").is_none() => {
            A::AudioVolume(number(&v["volume"], 100.)?.round() as u8)
        }
        _ => anyhow::bail!("Unsupported action settings"),
    };
    Ok(Op::Control(a))
}
impl Op {
    pub(super) fn command(&self, p: &Project, selected: usize) -> Result<A> {
        match self {
            Self::Wait(_) | Self::Variable(_) => anyhow::bail!("Expected transport action"),
            Self::Control(a) => Ok(a.clone()),
            Self::Slide {
                show,
                layout,
                index,
            } => {
                let s = match show.as_deref() {
                    None | Some("active") => p.shows.get(selected),
                    Some(key) => p.shows.iter().find(|s| s.key == key),
                }
                .context("Show unavailable")?;
                ensure!(
                    layout.as_deref().is_none_or(|l| l == s.layout()),
                    "Choose the action's original layout"
                );
                let c = s
                    .cues
                    .get(*index)
                    .filter(|c| !c.disabled)
                    .context("Slide unavailable")?;
                Ok(A::Cue {
                    show: s.key.clone(),
                    layout: s.layout().to_owned(),
                    slide: c.id.clone(),
                    index: *index,
                })
            }
        }
    }
}
pub(super) fn unconditional(row: &V) -> bool {
    (row["enabled"].is_null() || row["enabled"] == true)
        && (row["conditions"].is_null()
            || row["conditions"].as_object().is_some_and(|m| m.is_empty()))
}
/// A wait or nested trigger must not be split by the older immediate
/// clear/timer handlers. Preserve their behavior for simple native flags.
pub(crate) fn immediate(row: &V) -> bool {
    unconditional(row)
        && row["triggers"].as_array().is_some_and(|triggers| {
            triggers.len() <= MAX_STEPS
                && triggers.iter().all(|k| {
                    matches!(
                        string(k).split(':').next(),
                        Some(
                            "clear_background"
                                | "clear_audio"
                                | "clear_overlays"
                                | "stop_timers"
                                | "next_after_media"
                                | "pause_timers"
                                | "id_start_timer"
                                | "name_start_timer"
                                | "start_metronome"
                        )
                    )
                })
        })
}

#[derive(Clone, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(super) enum Target {
    Button(String),
    Slide(usize, usize),
}
#[derive(Default)]
struct Build {
    count: usize,
    steps: Vec<Step>,
    stack: Vec<String>,
    wait: Duration,
}
impl Build {
    fn named(&mut self, table: &V, key: &str) -> Result<()> {
        checked(key)?;
        ensure!(
            self.stack.len() < 8 && !self.stack.iter().any(|s| s == key),
            "Nested action loop or depth limit"
        );
        let row = table.get(key).context("Linked action unavailable")?;
        self.stack.push(key.to_owned());
        self.expand(table, row)?;
        self.stack.pop();
        Ok(())
    }
    fn expand(&mut self, table: &V, row: &V) -> Result<()> {
        ensure!(
            unconditional(row),
            "Disabled or conditional actions cannot run"
        );
        let triggers = row["triggers"].as_array().context("Missing trigger list")?;
        ensure!(!triggers.is_empty(), "Add at least one action step");
        for k in triggers {
            self.count += 1;
            ensure!(self.count <= MAX_STEPS, "More than 128 action steps");
            let key = checked(string(k))?;
            let t =
                spec(key).context("Unsupported step. External or unknown actions cannot run.")?;
            let value = &row["actionValues"][key];
            ensure!(
                value.is_null() || value.is_object(),
                "Invalid action values"
            );
            if t.0 == "run_action" {
                self.named(table, checked(string(&value["id"]))?)?;
            } else {
                let op = decode(t, value)?;
                if let Op::Wait(duration) = op {
                    self.wait += duration;
                    ensure!(
                        self.wait <= Duration::from_secs(6 * 3600),
                        "Action lasts over six hours"
                    );
                }
                self.steps.push(Step {
                    action: t.0,
                    label: label(key, value),
                    op,
                });
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug)]
pub(super) struct Plan {
    pub name: String,
    pub target: Target,
    pub steps: Vec<Step>,
}
impl Plan {
    pub(super) fn compile(p: &Project, target: Target) -> Result<Self> {
        let table = entries(p);
        let mut build = Build::default();
        let name = match &target {
            Target::Button(k) => {
                build.named(table, k)?;
                checked(string(&table[k]["name"]))?.to_owned()
            }
            Target::Slide(i, n) => {
                let show = p.shows.get(*i).context("Show unavailable")?;
                let cue = show.cues.get(*n).context("Slide unavailable")?;
                ensure!(!cue.disabled, "Slide is disabled");
                let rows = rows(show, cue)
                    .as_array()
                    .context("No actions on this slide")?;
                ensure!(rows.len() <= MAX_STEPS, "Too many actions on this slide");
                for row in rows
                    .iter()
                    .filter(|a| a["enabled"] != false && !immediate(a))
                {
                    build.expand(table, row)?;
                }
                format!(
                    "Slide {} • {}",
                    n + 1,
                    show.name().chars().take(120).collect::<String>()
                )
            }
        };
        ensure!(!build.steps.is_empty(), "No sequential actions to run");
        Ok(Self {
            name,
            target,
            steps: build.steps,
        })
    }
}

pub(super) struct Run {
    pub source: crate::action_history::Source,
    pub plan: Arc<Plan>,
    pub next: usize,
    pub due: Instant,
}
impl Run {
    pub fn new(plan: Arc<Plan>, now: Instant, source: crate::action_history::Source) -> Self {
        Self {
            source,
            plan,
            next: 0,
            due: now,
        }
    }
    pub fn advance(&mut self, now: Instant) -> Option<Op> {
        if now < self.due {
            return None;
        }
        let op = self.plan.steps.get(self.next)?.op.clone();
        self.next += 1;
        if let Op::Wait(delay) = op {
            self.due = now + delay;
        }
        Some(op)
    }
    pub fn complete(&self, now: Instant) -> bool {
        self.next == self.plan.steps.len() && now >= self.due
    }
}

use super::{KINDS, Marquee, PHASES, Phases};
use crate::{
    Desk, V, json, position,
    timing::Timing,
    transition::{DIRECTIONS, EASINGS, Transition, cycle},
};
use anyhow::{Result, ensure};
use std::{collections::BTreeMap, time::Instant};

const SCROLL: [&str; 5] = [
    "none",
    "right_left",
    "left_right",
    "bottom_top",
    "top_bottom",
];
pub(super) const BASE: usize = 3;
const DELAYS: [&str; 2] = ["showTimer", "hideTimer"];

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Toggle,
    Phase(usize),
    Kind(&'static str),
    Ease,
    Duration(i32),
    Offset,
    Direction,
    Follow,
    Inherit,
    Play,
    Stop,
    Scroll,
    Speed(i16),
    Gap(i16),
    Wait(usize, i32),
    Display(i32),
}

impl Action {
    fn edit(self) -> bool {
        !matches!(
            self,
            Self::Toggle | Self::Phase(_) | Self::Play | Self::Stop
        )
    }
    fn scrolling(self) -> bool {
        matches!(self, Self::Scroll | Self::Speed(_) | Self::Gap(_))
    }
}

// File directions are relative to the incoming item. On exit the easing
// runs backwards, so the operator-facing arrows must be reversed too.
pub(super) fn direction(stored: &'static str, phase: usize) -> &'static str {
    if phase != 1 {
        return stored;
    }
    match stored {
        "left_right" => "right_left",
        "right_left" => "left_right",
        "bottom_top" => "top_bottom",
        _ => "bottom_top",
    }
}

#[derive(Clone, Copy)]
pub(super) struct Settings {
    pub phases: Phases,
    pub scroll: Marquee,
    pub delays: [u32; 2],
    pub display_ms: u32,
    display_changed: bool,
    edited: [bool; 4],
    reset: bool,
    scroll_changed: bool,
    delay_changed: [bool; 2],
}

impl Settings {
    fn new(raw: &V) -> Self {
        let timing = Timing::read(&raw["actions"]);
        Self {
            phases: timing.custom.unwrap_or_default(),
            delays: timing.delays,
            display_ms: timing.display_ms,
            display_changed: false,
            scroll: Marquee::read(&raw["scrolling"]).unwrap_or_default(),
            edited: [false; 4],
            reset: false,
            scroll_changed: false,
            delay_changed: [false; 2],
        }
    }
    fn changed(&self) -> bool {
        self.scroll_changed
            || self.reset
            || self.edited.contains(&true)
            || self.display_changed
            || self.delay_changed.contains(&true)
    }
    pub fn current(&self, phase: usize, global: Transition) -> Transition {
        if phase == BASE {
            self.phases.base
        } else {
            self.phases.choose(phase != 1, phase == 2)
        }
        .unwrap_or(global)
    }
    fn edit(&mut self, phase: usize, cmd: Action, global: Transition) {
        use self::Action::*;
        match cmd {
            Inherit => {
                self.phases = Phases::default();
                self.reset = true;
                self.edited = [false; 4];
            }
            Follow if phase < BASE => {
                self.phases.parts[phase] = None;
                self.edited[phase] = true;
            }
            Display(by) => {
                self.display_ms = self.display_ms.saturating_add_signed(by).min(86_400_000);
                self.display_changed = true;
            }
            Wait(index, by) if index < DELAYS.len() => {
                self.delays[index] = self.delays[index].saturating_add_signed(by).min(86_400_000);
                self.delay_changed[index] = true;
            }
            Scroll | Speed(_) | Gap(_) => {
                self.scroll_changed = true;
                match cmd {
                    Scroll => self.scroll.direction = cycle(&SCROLL, self.scroll.direction),
                    Speed(n) => {
                        self.scroll.seconds = (self.scroll.seconds + n as f32).clamp(1., 3600.)
                    }
                    Gap(n) => self.scroll.gap = (self.scroll.gap + n as f32).clamp(-100., 2000.),
                    _ => unreachable!(),
                }
            }
            _ => {
                let mut t = self.current(phase, global);
                match cmd {
                    Kind(kind) if KINDS.contains(&kind) => {
                        t.kind = kind;
                        if t.kind == "spin" {
                            super::spin::warm();
                        }
                        if t.kind == "crossfade" {
                            t.offset = 0;
                        }
                        if t.kind != "none" && t.duration == 0 {
                            t.duration = 500;
                        }
                    }
                    Ease => t.easing = cycle(&EASINGS, t.easing),
                    Direction => {
                        t.direction =
                            direction(cycle(&DIRECTIONS, direction(t.direction, phase)), phase)
                    }
                    Duration(n) => t.duration = t.duration.saturating_add_signed(n).min(60000),
                    Offset => {
                        t.offset = if t.offset >= 100 {
                            0
                        } else {
                            (t.offset + 10).min(100)
                        }
                    }
                    _ => return,
                }
                self.edited[phase] = true;
                if phase == BASE {
                    self.phases.base = Some(t);
                } else {
                    self.phases.parts[phase] = Some(t);
                }
            }
        }
    }
    // Validate the whole group before touching even the first member.
    fn validate(&self, item: &V) -> Result<()> {
        ensure!(
            item.is_object() && position::writable(item),
            "Item missing, locked or read-only"
        );
        let object = |v: &V| v.is_null() || v.is_object();
        ensure!(
            !self.scroll_changed || object(&item["scrolling"]),
            "Invalid scrolling settings"
        );
        let a = &item["actions"];
        ensure!(object(a), "Invalid item actions");
        let transition = &a["transition"];
        if !self.reset && self.edited.contains(&true) {
            ensure!(object(transition), "Invalid item transition");
            let custom_ok = |n: usize, t: Option<Transition>, raw: &V| {
                !(self.edited[n] && t.is_some_and(|t| matches!(t.kind, "slide" | "fly")))
                    || object(&raw["custom"])
            };
            ensure!(
                custom_ok(BASE, self.phases.base, transition),
                "Invalid base transition settings"
            );
            for (i, key) in PHASES.iter().enumerate() {
                ensure!(
                    !self.edited[i] || object(&transition[*key]),
                    "Invalid transition phase"
                );
                ensure!(
                    custom_ok(i, self.phases.parts[i], &transition[*key]),
                    "Invalid phase settings"
                );
            }
        }
        Ok(())
    }
    fn apply(&self, item: &mut V) {
        if self.scroll_changed {
            item["scrolling"]["type"] = json!(self.scroll.direction);
            item["scrolling"]["speed"] = json!(self.scroll.seconds);
            item["scrolling"]["gap"] = json!(self.scroll.gap);
        }
        if self.display_changed {
            if self.display_ms > 0 {
                item["actions"]["displayDuration"] = json!(f64::from(self.display_ms) / 1000.);
            } else if let Some(a) = item.get_mut("actions").and_then(V::as_object_mut) {
                a.remove("displayDuration");
            }
        }
        for (i, key) in DELAYS.iter().enumerate() {
            if self.delay_changed[i] {
                item["actions"][*key] = json!(f64::from(self.delays[i]) / 1000.);
            }
        }
        if self.reset
            && let Some(a) = item.get_mut("actions").and_then(V::as_object_mut)
        {
            a.remove("transition");
        }
        if self.edited[BASE]
            && let Some(t) = self.phases.base
        {
            write_transition(&mut item["actions"]["transition"], t);
        }
        for (i, &key) in PHASES.iter().enumerate() {
            if !self.edited[i] {
                continue;
            }
            if let Some(t) = self.phases.parts[i] {
                write_transition(&mut item["actions"]["transition"][key], t);
            } else if let Some(t) = item
                .get_mut("actions")
                .and_then(|a| a.get_mut("transition"))
                .and_then(V::as_object_mut)
            {
                t.remove(key);
            }
        }
        if self.edited.contains(&true)
            && let Some(a) = item.get_mut("actions").and_then(V::as_object_mut)
            && a.get("transition")
                .and_then(V::as_object)
                .is_some_and(|v| v.is_empty())
        {
            a.remove("transition");
        }
    }
}

fn write_transition(part: &mut V, t: Transition) {
    part["type"] = json!(t.kind);
    part["duration"] = json!(t.duration);
    part["fadeInOffset"] = json!(t.offset);
    part["easing"] = json!(t.easing);
    if matches!(t.kind, "slide" | "fly") {
        if !part["custom"].is_object() {
            part["custom"] = json!({});
        }
        part["custom"]["direction"] = json!(t.direction);
    }
}

pub struct Draft {
    pub(super) open: bool,
    pub(super) phase: usize,
    pub(super) preview: Option<Instant>,
    primary: Settings,
    // Sibling edits never make an empty media-only slide acquire a text box.
    // Keep them by source item number until the same transaction as drag/resize.
    others: BTreeMap<usize, Settings>,
}

impl Draft {
    pub fn new(raw: &V) -> Self {
        let primary = Settings::new(raw);
        let phase = primary
            .phases
            .parts
            .iter()
            .position(Option::is_some)
            .unwrap_or(BASE);
        Self {
            open: false,
            phase,
            preview: None,
            primary,
            others: Default::default(),
        }
    }
    pub fn changed(&self) -> bool {
        self.primary.changed()
    }
    pub fn group_changed(&self) -> bool {
        !self.others.is_empty()
    }
    pub(super) fn settings(&self, primary: usize, id: usize, raw: &V) -> Settings {
        if id == primary {
            self.primary
        } else {
            self.others
                .get(&id)
                .copied()
                .unwrap_or_else(|| Settings::new(raw))
        }
    }
    fn control(&mut self, cmd: Action) {
        match cmd {
            Action::Toggle => {
                self.open = !self.open;
                self.preview = None;
                return;
            }
            Action::Stop => {
                self.preview = None;
                return;
            }
            Action::Phase(i) => self.phase = i.min(BASE),
            _ => {}
        }
        self.preview = Some(Instant::now());
    }
    #[cfg(test)]
    pub(super) fn command(&mut self, cmd: Action, global: Transition) {
        self.control(cmd);
        if cmd.edit() {
            self.primary.edit(self.phase, cmd, global);
        }
    }
    pub fn write(&self, item: &mut V) -> Result<()> {
        self.primary.validate(item)?;
        self.primary.apply(item);
        Ok(())
    }
    pub fn write_groups(&self, items: &mut V) -> Result<()> {
        for (&id, settings) in &self.others {
            settings.validate(&items[id])?;
        }
        for (&id, settings) in &self.others {
            settings.apply(&mut items[id]);
        }
        Ok(())
    }
    pub(super) fn selected(
        &mut self,
        primary: usize,
        ids: impl Iterator<Item = usize>,
        items: &V,
        cmd: Action,
        global: Transition,
    ) -> Result<()> {
        let mut changes = Vec::new();
        for id in ids {
            let mut settings = self.settings(primary, id, &items[id]);
            settings.edit(self.phase, cmd, global);
            settings.validate(&items[id])?;
            changes.push((id, settings));
        }
        ensure!(!changes.is_empty(), "Select a layer first");
        for (id, settings) in changes {
            if id == primary {
                self.primary = settings;
            } else if settings.changed() {
                self.others.insert(id, settings);
            }
        }
        self.control(cmd);
        Ok(())
    }
}

impl Desk {
    pub(crate) fn animate_item(&mut self, cmd: Action) -> Result<()> {
        ensure!(self.page == "Edit", "Open Edit first");
        if !cmd.edit() {
            self.editor.animation.control(cmd);
            return Ok(());
        }
        let show = &self.selection.project.shows[self.selection.show];
        let e = &mut self.editor;
        position::validate(show, &e.cue)?;
        let items = &show.data["slides"][&e.cue.id]["items"];
        let primary = e.style.item;
        if !e.position.active() {
            ensure!(
                items[primary].is_object() || items.as_array().is_none_or(Vec::is_empty),
                "Select a layer to animate"
            );
            ensure!(position::writable(&items[primary]), "This item is locked");
            e.animation
                .primary
                .edit(e.animation.phase, cmd, e.transitions[0]);
            e.animation.control(cmd);
            return Ok(());
        }
        ensure!(
            e.position.ids.iter().all(|id| e
                .cue
                .layers
                .binary_search_by_key(id, |l| l.item)
                .is_ok()),
            "Selected layer is hidden or unavailable"
        );
        ensure!(!cmd.scrolling(), "Select a single text box to scroll");
        ensure!(
            !matches!(cmd, Action::Wait(..)) || !e.position.ids.contains(&primary),
            "Edit text box delays separately"
        );
        e.animation.selected(
            primary,
            e.position.ids.iter().copied(),
            items,
            cmd,
            e.transitions[0],
        )
    }
}

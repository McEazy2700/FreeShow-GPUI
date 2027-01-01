//! Native timers and event scheduling. Definitions are global to this user,
//! while running counters, selected output and the current edit are per session.
#[path = "../api/timers.rs"]
mod api_timers;
mod timer_history;
pub(crate) use api_timers::TimerEdit;
mod ical;
#[path = "../indicators/planner.rs"]
mod indicator_bridge;
mod model;
mod subscription;
#[cfg(test)]
mod tests;
mod view;

use crate::{Desk, Field, Screen, field, home, id, value};
use anyhow::{Context as _, Result, ensure};
use chrono::{Datelike, Local, Months, NaiveDate, Timelike};
use gpui::{App, Context, Window};
pub use model::LiveTimer;
use model::*;
use std::{collections::HashMap, time::Instant};

#[derive(Clone, Debug)]
pub enum Action {
    NewTimer,
    EditTimer(String),
    SaveTimer,
    TimerHistory(bool),
    ChangeTarget,
    ChooseEvent(String),
    Hours,
    Overflow,
    WarnFlash,
    Bar,
    Toggle(String),
    Reset(String),
    Show(String),
    PauseAll,
    ResetAll,
    DeleteTimer(String),
    ConfirmTimer(String),
    Month(i32),
    Day(NaiveDate),
    Today,
    NewEvent,
    ImportCalendar,
    Feed(subscription::Command),
    ExportCalendar,
    EditEvent(String),
    CancelEvent,
    SaveEvent,
    DeleteEvent(String),
    ConfirmEvent(String),
    Repeat,
    AllDay,
    ChangeAction,
    SetAction(Trigger),
    Color(u32),
    PauseSchedule,
    EventTimer(String),
    Dismiss,
}

struct TimerForm {
    spec: TimerSpec,
    name: Field,
    start: Field,
    end: Field,
    clock: Field,
    warn: Field,
}
impl TimerForm {
    fn new(spec: TimerSpec, w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self {
            name: field(&spec.name, "Timer name", 1, w, cx),
            start: field(&label(spec.start, true), "05:00", 1, w, cx),
            end: field(&label(spec.end, true), "00:00", 1, w, cx),
            clock: field(
                if let Target::Clock(t) = &spec.target {
                    t
                } else {
                    "12:00"
                },
                "HH:MM",
                1,
                w,
                cx,
            ),
            warn: field(
                &spec.warn.map(|n| n.to_string()).unwrap_or_default(),
                "Off",
                1,
                w,
                cx,
            ),
            spec,
        }
    }
    fn read(&self, cx: &App) -> Result<TimerSpec> {
        let mut t = self.spec.clone();
        t.name = value(&self.name, cx).trim().to_owned();
        ensure!(!t.name.is_empty(), "Enter the timer name");
        match &t.target {
            Target::Counter => {
                t.start = seconds(&value(&self.start, cx))?;
                t.end = seconds(&value(&self.end, cx))?;
                ensure!(t.start != t.end, "Use different start and end times");
            }
            Target::Clock(_) => {
                t.target = Target::Clock(time(&value(&self.clock, cx))?.to_string())
            }
            Target::Event(id) => ensure!(!id.is_empty(), "Select a calendar event"),
        }
        let warn = value(&self.warn, cx);
        if warn.trim().is_empty() {
            if t.warn.is_some() {
                t.set_warning(false);
            }
        } else {
            t.warn = Some(seconds(&warn)?);
            t.inactive_warn = None;
        }
        Ok(t)
    }
}
struct EventForm {
    event: Event,
    name: Field,
    start: Field,
    end: Field,
    from_time: Field,
    to_time: Field,
    notes: Field,
    location: Field,
    interval: Field,
    count: Field,
    until: Field,
}
impl EventForm {
    fn new(event: Event, w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self {
            name: field(&event.name, "Event name", 1, w, cx),
            start: field(&event.from.date().to_string(), "YYYY-MM-DD", 1, w, cx),
            end: field(&event.to.date().to_string(), "YYYY-MM-DD", 1, w, cx),
            from_time: field(&event.from.time().to_string(), "HH:MM", 1, w, cx),
            to_time: field(&event.to.time().to_string(), "HH:MM", 1, w, cx),
            notes: field(&event.notes, "Notes", 3, w, cx),
            location: field(&event.location, "Location", 1, w, cx),
            interval: field(&event.interval.to_string(), "1", 1, w, cx),
            count: field(
                &event.count.map(|s| s.to_string()).unwrap_or_default(),
                "No limit",
                1,
                w,
                cx,
            ),
            until: field(event.until.as_deref().unwrap_or(""), "YYYY-MM-DD", 1, w, cx),
            event,
        }
    }
    fn read(&self, cx: &App) -> Result<Event> {
        let mut e = self.event.clone();
        e.name = value(&self.name, cx).trim().to_owned();
        e.location = value(&self.location, cx);
        e.notes = value(&self.notes, cx);
        if e.source.is_some() {
            e.action = Trigger::Notice;
            e.valid()?;
            return Ok(e);
        }
        let start = date(&value(&self.start, cx))?;
        let end = date(&value(&self.end, cx))?;
        e.from = if e.all_day {
            start.and_hms_opt(0, 0, 0).unwrap()
        } else {
            start.and_time(time(&value(&self.from_time, cx))?)
        };
        e.to = if e.all_day {
            end.and_hms_opt(23, 59, 59).unwrap()
        } else {
            end.and_time(time(&value(&self.to_time, cx))?)
        };
        if e.frequency != Frequency::Once {
            e.interval = value(&self.interval, cx)
                .trim()
                .parse()
                .context("Enter a positive repeat interval")?;
            let count = value(&self.count, cx);
            e.count = if count.trim().is_empty() {
                None
            } else {
                Some(
                    count
                        .trim()
                        .parse()
                        .context("Enter a positive occurrence count")?,
                )
            };
            let until = value(&self.until, cx);
            e.until = if until.trim().is_empty() {
                None
            } else {
                Some(date(&until)?.to_string())
            };
        } else {
            e.count = None;
            e.until = None;
            e.interval = 1;
        }
        e.valid()?;
        Ok(e)
    }
}
pub struct Planner {
    library: Library,
    feeds: subscription::Feeds,
    imported: Vec<TimerSpec>,
    running: HashMap<String, Run>,
    slide_timer: Option<String>,
    origin: Instant,
    schedule: Scheduler,
    day: NaiveDate,
    timer_form: TimerForm,
    timer_history: timer_history::History,
    event_form: Option<EventForm>,
    confirmation: Option<String>,
    load_error: Option<String>,
}
fn path() -> std::path::PathBuf {
    home().join("planning.json")
}
impl Planner {
    pub fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        let (library, load_error) = match Library::load(&path()) {
            Ok(l) => (l, None),
            Err(e) => (
                Library::default(),
                Some(format!(
                    "Cannot read planning.json. The original is protected. {e}"
                )),
            ),
        };
        let wall = now();
        Self {
            timer_history: Default::default(),
            timer_form: TimerForm::new(
                library
                    .timers
                    .first()
                    .cloned()
                    .unwrap_or_else(|| TimerSpec {
                        id: id(),
                        ..Default::default()
                    }),
                w,
                cx,
            ),
            library,
            load_error,
            imported: vec![],
            running: HashMap::new(),
            slide_timer: None,
            origin: Instant::now(),
            schedule: Scheduler::new(wall),
            feeds: Default::default(),
            day: wall.date(),
            event_form: None,
            confirmation: None,
        }
    }
    fn update(&mut self, change: impl FnOnce(&mut Library)) -> Result<()> {
        if let Some(e) = &self.load_error {
            anyhow::bail!("{e}");
        }
        let mut l = self.library.clone();
        change(&mut l);
        l.save(&path())?;
        if self
            .library
            .events
            .iter()
            .map(|e| &e.id)
            .ne(l.events.iter().map(|e| &e.id))
        {
            self.timer_history.calendar_changed(&l);
        }
        self.library = l;
        Ok(())
    }
    fn tick(&self) -> Tick {
        Tick {
            wall: now(),
            elapsed: self.origin.elapsed(),
        }
    }
    fn timers(&self) -> impl Iterator<Item = &TimerSpec> {
        self.library.timers.iter().chain(self.imported.iter())
    }
    pub(crate) fn dynamic_timer(&self, id: &str) -> Option<(i64, bool)> {
        let spec = self.spec(id)?;
        let (seconds, left) = spec.value(
            &self.running.get(id).copied().unwrap_or_default(),
            self.tick(),
            &self.library.events,
        )?;
        Some((seconds, spec.overflow && left < 0))
    }
    pub fn timer_choices(&self) -> impl Iterator<Item = (&str, &str)> {
        self.timers().map(|t| (t.id.as_str(), t.name.as_str()))
    }
    pub fn stage_clock(&self, id: Option<&str>) -> Option<LiveTimer> {
        // Auto picks the first running counter, a paused one, then a clock.
        // A stage selection never changes the audience's timer overlay.
        let tick = self.tick();
        let id = id.or_else(|| {
            self.timers()
                .filter_map(|t| {
                    let rank = if t.target != Target::Counter {
                        2
                    } else if let Some(run) = self.running.get(&t.id) {
                        if run.running() && !t.finished(run, tick) {
                            0
                        } else {
                            1
                        }
                    } else {
                        return None;
                    };
                    Some((rank, t.id.as_str()))
                })
                .min_by_key(|(rank, _)| *rank)
                .map(|(_, id)| id)
        })?;
        self.display(id, tick)
    }
    fn spec(&self, id: &str) -> Option<&TimerSpec> {
        self.timers().find(|t| t.id == id)
    }
    fn display(&self, id: &str, tick: Tick) -> Option<LiveTimer> {
        self.spec(id).map(|t| {
            t.display(
                &self.running.get(id).copied().unwrap_or_default(),
                tick,
                &self.library.events,
            )
        })
    }
    fn start(&mut self, id: &str, tick: Tick, force: bool) {
        let Some(t) = self.spec(id) else {
            return;
        };
        if t.target != Target::Counter {
            return;
        }
        let mut run = self.running.get(id).copied().unwrap_or_default();
        if t.finished(&run, tick) {
            run = Run::default();
        }
        if run.running() && !force {
            run.pause(tick.elapsed);
        } else {
            run.play(tick.elapsed);
        }
        self.running.insert(id.to_owned(), run);
    }
    pub(crate) fn start_references(&mut self, screen: &mut Screen, ids: &[String]) -> Result<()> {
        ensure!(
            !ids.is_empty()
                && ids
                    .iter()
                    .all(|id| self.spec(id).is_some_and(|t| t.target == Target::Counter)),
            "A linked counter is missing or unsupported"
        );
        let now = self.tick();
        for id in ids {
            self.start(id, now, true);
        }
        self.refresh(screen, now);
        Ok(())
    }
    pub fn remote(&mut self, screen: &mut Screen, action: &str, key: &str) -> Result<()> {
        let tick = self.tick();
        if action == "stop_timers" {
            self.stop(screen);
            screen.timer = None;
            return Ok(());
        }
        if action == "pause_timers" {
            self.pause_all(tick);
        } else {
            let spec = if action.starts_with("name_") {
                self.timers().find(|t| t.name.eq_ignore_ascii_case(key))
            } else if key.is_empty() && action == "start_timer" {
                self.timers().next()
            } else {
                self.spec(key)
            };
            let id = spec.context("Timer unavailable")?.id.clone();
            match action {
                "start_timer" | "id_start_timer" | "name_start_timer" => {
                    self.start(&id, tick, true);
                    self.show(screen, &id, tick);
                }
                "id_pause_timer" | "name_pause_timer" => {
                    if let Some(run) = self.running.get_mut(&id) {
                        run.pause(tick.elapsed);
                    }
                }
                "id_stop_timer" | "name_stop_timer" => {
                    self.running.remove(&id);
                }
                _ => anyhow::bail!("Unsupported timer action"),
            }
        }
        self.refresh(screen, tick);
        Ok(())
    }
    fn pause_all(&mut self, tick: Tick) {
        for run in self.running.values_mut() {
            run.pause(tick.elapsed);
        }
    }
    fn show(&mut self, screen: &mut Screen, id: &str, tick: Tick) {
        if let Some(display) = self.display(id, tick) {
            self.slide_timer = None;
            screen.timer = None;
            screen.named_timer = Some(display);
        }
    }
    fn refresh(&self, screen: &mut Screen, tick: Tick) -> bool {
        let Some(active) = &screen.named_timer else {
            return false;
        };
        let next = self.display(&active.id, tick);
        if screen.named_timer == next {
            return false;
        }
        screen.named_timer = next;
        true
    }
    pub fn stop(&mut self, screen: &mut Screen) {
        self.running.clear();
        screen.named_timer = None;
    }
    pub fn slide(
        &mut self,
        project: &crate::Project,
        show_index: usize,
        index: usize,
        screen: &mut Screen,
    ) {
        let show = &project.shows[show_index];
        if let Some(previous) = self.slide_timer.take()
            && screen
                .named_timer
                .as_ref()
                .is_some_and(|t| t.id == previous)
        {
            screen.named_timer = None;
        }
        let cue = &show.cues[index];
        let opts = show.options(cue);
        let start = crate::actions::has(opts, "start_slide_timers", "startTimer");
        let tick = self.tick();
        let mut shown = false;
        for (i, item) in show.data["slides"][&cue.id]["items"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
        {
            let raw = &item["timer"];
            if !raw.is_object() && !item["timerId"].is_string() {
                continue;
            }
            let key = raw["id"]
                .as_str()
                .or(item["timerId"].as_str())
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .unwrap_or_else(|| format!("{}-{}-{i}", show.key, cue.id));
            let native = item["type"] == "timer";
            // A reference to a saved timer is not a zero-length definition.
            // Keep unbound "Auto" widgets following the active timer.
            let saved = project
                .interchange_data
                .as_deref()
                .and_then(|m| m["manifest"]["timers"].get(&key));
            let raw = saved.filter(|d| d.is_object()).unwrap_or(raw);
            if native
                && self.spec(&key).is_none()
                && (!raw["type"].is_string()
                    && !raw["start"].is_number()
                    && !raw["end"].is_number()
                    || raw["startDynamic"].is_string()
                    || raw["endDynamic"].is_string())
            {
                continue;
            }
            if self.spec(&key).is_none() && raw.is_object() {
                let target = match raw["type"].as_str() {
                    Some("clock") => Target::Clock(raw["time"].as_str().unwrap_or("00:00").into()),
                    Some("event") => Target::Event(raw["event"].as_str().unwrap_or("").into()),
                    Some("counter" | "countdown") | None => Target::Counter,
                    _ => continue,
                };
                self.imported.push(TimerSpec {
                    id: key.clone(),
                    target,
                    name: raw["name"].as_str().unwrap_or(show.name()).into(),
                    start: raw["start"].as_i64().unwrap_or(0).clamp(0, 315360000),
                    end: raw["end"].as_i64().unwrap_or(0).clamp(0, 315360000),
                    hours: raw["showHours"] != false,
                    overflow: raw["overflow"] == true,
                    warn: (raw["warn"] == true).then(|| raw["warnOffset"].as_i64().unwrap_or(30)),
                    inactive_warn: None,
                    warn_color: raw["warnColor"].as_str().and_then(timer_color),
                    overflow_color: raw["overflowColor"].as_str().and_then(timer_color),
                    flash: raw["warnFlash"] == true,
                    bar: raw["viewType"] == "line",
                });
            }
            if self.spec(&key).is_none() {
                continue;
            }
            if start {
                self.start(&key, tick, true);
            }
            if !shown && !native {
                self.show(screen, &key, tick);
                self.slide_timer = Some(key.clone());
                shown = true;
            }
        }
        for action in opts["actions"]["slideActions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|a| a["enabled"] != false)
            .filter(|a| crate::macros::immediate(a))
        {
            for trigger in action["triggers"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|t| t.as_str())
            {
                let data = &action["actionValues"][trigger];
                match trigger.split(':').next() {
                    Some("pause_timers") => self.pause_all(tick),
                    Some("id_start_timer") => {
                        if let Some(key) = data["id"].as_str() {
                            self.start(key, tick, true);
                        }
                    }
                    Some("name_start_timer") => {
                        let found = self
                            .timers()
                            .find(|t| t.name == data["value"])
                            .map(|t| t.id.clone());
                        if let Some(key) = found {
                            self.start(&key, tick, true);
                        }
                    }
                    _ => {}
                }
            }
        }
        self.refresh(screen, tick);
    }
}
impl Desk {
    pub fn tick_plan(&mut self, cx: &mut Context<Self>) -> bool {
        let p = &mut self.planner;
        let tick = p.tick();
        let due = p.schedule.due(&p.library.events, tick.wall);
        let mut repaint = !due.is_empty() || self.page == "Timers" || self.drawer == "Timers";
        for (name, trigger) in due {
            if (self.locked || self.page == "Edit") && trigger != Trigger::Notice {
                self.status = format!("{name} • Skipped while editing or locked");
                continue;
            }
            self.status = name;
            match trigger {
                Trigger::Notice => {}
                Trigger::Timer(id) => {
                    if self.planner.spec(&id).is_some() {
                        self.planner.start(&id, tick, true);
                        self.planner.show(&mut self.screen, &id, tick);
                    } else {
                        self.status.push_str(" • Timer unavailable");
                    }
                }
                Trigger::Next => self.step(1, cx),
                Trigger::Previous => self.step(-1, cx),
                Trigger::Clear => {
                    self.macros.disarm();
                    self.clear_program(cx);
                }
                Trigger::Show(id) => {
                    if let Some((show, cue)) = self
                        .project()
                        .shows
                        .iter()
                        .enumerate()
                        .find(|(_, s)| s.key == id)
                        .and_then(|(i, s)| s.cues.iter().position(|c| !c.disabled).map(|n| (i, n)))
                    {
                        self.selection.show = show;
                        self.take(cue, cx);
                    } else {
                        self.status.push_str(" • Show unavailable in this project");
                    }
                }
            }
        }
        repaint |= self.planner.refresh(&mut self.screen, tick);
        repaint
    }
    pub fn plan(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) -> Result<()> {
        use Action::*;
        let first_show = self
            .project()
            .shows
            .first()
            .map(|s| s.key.clone())
            .unwrap_or_default();
        let p = &mut self.planner;
        let tick = p.tick();
        let active = self.screen.named_timer.as_ref().map(|t| t.id.as_str());
        let affects_output = match &action {
            ImportCalendar | Show(_) | ResetAll | PauseAll => true,
            Toggle(id) | Reset(id) | ConfirmTimer(id) => {
                active == Some(id) || self.displays.uses_timer(&self.designer, Some(id))
            }
            SaveTimer => {
                active == Some(&p.timer_form.spec.id)
                    || self
                        .displays
                        .uses_timer(&self.designer, Some(&p.timer_form.spec.id))
            }
            SaveEvent | ConfirmEvent(_) => {
                self.displays.uses_timer(&self.designer, None)
                    || active
                        .and_then(|key| p.spec(key))
                        .is_some_and(|t| matches!(t.target, Target::Event(_)))
            }
            _ => false,
        };
        ensure!(!self.locked || !affects_output, "Unlock output first");
        let confirming = p.confirmation.take();
        match action {
            TimerHistory(redo) => return self.timer_history(redo, w, cx),
            Feed(op) => return self.feed_command(op, w, cx),
            ImportCalendar => {
                self.import_calendar(cx);
                return Ok(());
            }
            ExportCalendar => return self.export_calendar(cx),
            NewTimer | EditTimer(_) => {
                let t = if let EditTimer(ref k) = action {
                    p.spec(k).cloned().context("Timer unavailable")?
                } else {
                    TimerSpec {
                        id: id(),
                        name: String::new(),
                        ..Default::default()
                    }
                };
                p.timer_form = TimerForm::new(t, w, cx);
                self.page = "Timers";
                self.drawer = "";
            }
            ChangeTarget => {
                p.timer_form.spec.target = match &p.timer_form.spec.target {
                    Target::Counter => Target::Clock("12:00".into()),
                    Target::Clock(_) => Target::Event(
                        p.library
                            .events
                            .first()
                            .map(|e| e.id.clone())
                            .unwrap_or_default(),
                    ),
                    Target::Event(_) => Target::Counter,
                }
            }
            ChooseEvent(key) => p.timer_form.spec.target = Target::Event(key),
            Hours => p.timer_form.spec.hours ^= true,
            Overflow => p.timer_form.spec.overflow ^= true,
            WarnFlash => p.timer_form.spec.flash ^= true,
            Bar => p.timer_form.spec.bar ^= true,
            SaveTimer => {
                let t = p.timer_form.read(cx)?;
                if let Target::Event(ref key) = t.target {
                    ensure!(
                        p.library.events.iter().any(|e| e.id == *key),
                        "Choose an existing event"
                    );
                }
                let before = p.library.timers.iter().find(|a| a.id == t.id).cloned();
                p.update(|l| {
                    if let Some(old) = l.timers.iter_mut().find(|a| a.id == t.id) {
                        *old = t.clone();
                    } else {
                        l.timers.push(t.clone());
                    }
                })?;
                if let Some(before) = before {
                    p.timer_history.push(before, t.clone());
                } else {
                    p.timer_history.forget(&t.id);
                }
                p.imported.retain(|a| a.id != t.id);
                p.running.remove(&t.id);
                p.timer_form = TimerForm::new(t, w, cx);
                self.status = "Timer saved".into();
            }
            Toggle(key) => p.start(&key, tick, false),
            Reset(key) => {
                p.running.remove(&key);
            }
            Show(key) => {
                if active == Some(&key) {
                    self.screen.named_timer = None;
                } else {
                    p.show(&mut self.screen, &key, tick);
                }
            }
            PauseAll => p.pause_all(tick),
            ResetAll => p.stop(&mut self.screen),
            DeleteTimer(key) | DeleteEvent(key) => p.confirmation = Some(key),
            ConfirmTimer(key) => {
                ensure!(confirming.as_ref() == Some(&key), "Confirm deletion first");
                ensure!(
                    !p.library
                        .events
                        .iter()
                        .any(|e| e.action == Trigger::Timer(key.clone())),
                    "Change scheduled events that use this timer first"
                );
                p.update(|l| l.timers.retain(|t| t.id != key))?;
                p.timer_history.forget(&key);
                p.running.remove(&key);
                p.imported.retain(|t| t.id != key);
                if p.timer_form.spec.id == key {
                    p.timer_form = TimerForm::new(
                        TimerSpec {
                            id: id(),
                            name: String::new(),
                            ..Default::default()
                        },
                        w,
                        cx,
                    );
                }
            }
            Month(delta) => {
                let first = p.day.with_day(1).unwrap();
                let candidate = if delta < 0 {
                    first.checked_sub_months(Months::new(1))
                } else {
                    first.checked_add_months(Months::new(1))
                };
                if let Some(day) = candidate.filter(|d| (1..=9998).contains(&d.year())) {
                    p.day = day;
                }
            }
            Day(day) => p.day = day,
            Today => p.day = Local::now().date_naive(),
            NewEvent | EditEvent(_) => {
                let event = if let EditEvent(ref key) = action {
                    p.library
                        .events
                        .iter()
                        .find(|e| e.id == *key)
                        .cloned()
                        .context("Event unavailable")?
                } else {
                    let from = if p.day == tick.wall.date() {
                        tick.wall.with_second(0).unwrap() + chrono::Duration::minutes(5)
                    } else {
                        p.day.and_hms_opt(9, 0, 0).unwrap()
                    };
                    Event {
                        id: id(),
                        name: String::new(),
                        from,
                        to: from + chrono::Duration::hours(1),
                        all_day: false,
                        location: String::new(),
                        notes: String::new(),
                        color: 0xf0008c,
                        frequency: Frequency::Once,
                        interval: 1,
                        count: None,
                        until: None,
                        action: Trigger::Notice,
                        source: None,
                    }
                };
                p.event_form = Some(EventForm::new(event, w, cx));
            }
            CancelEvent => p.event_form = None,
            SaveEvent => {
                let e = p.event_form.as_ref().context("Choose an event")?.read(cx)?;
                match &e.action {
                    Trigger::Show(key) | Trigger::Timer(key) => {
                        ensure!(!key.is_empty(), "Select a target for this action")
                    }
                    _ => {}
                }
                let date = e.from.date();
                p.update(|l| {
                    if let Some(old) = l.events.iter_mut().find(|a| a.id == e.id) {
                        *old = e;
                    } else {
                        l.events.push(e);
                    }
                    l.events.sort_by_key(|e| e.from);
                })?;
                p.day = date;
                p.event_form = None;
                self.status = "Event saved".into();
            }
            ConfirmEvent(key) => {
                ensure!(confirming.as_ref() == Some(&key), "Confirm deletion first");
                ensure!(
                    !p.timers().any(|t| t.target == Target::Event(key.clone())),
                    "Change timers counting down to this event first"
                );
                p.update(|l| l.events.retain(|e| e.id != key))?;
                p.event_form = None;
            }
            PauseSchedule => p.schedule.paused ^= true,
            EventTimer(key) => {
                let event = p
                    .library
                    .events
                    .iter()
                    .find(|e| e.id == key)
                    .context("Event unavailable")?;
                p.timer_form = TimerForm::new(
                    TimerSpec {
                        id: id(),
                        name: event.name.clone(),
                        target: Target::Event(key),
                        ..Default::default()
                    },
                    w,
                    cx,
                );
                self.page = "Timers";
                self.drawer = "";
            }
            Repeat | AllDay | ChangeAction | SetAction(_) | Color(_) => {
                let e = &mut p.event_form.as_mut().context("Choose an event")?.event;
                match action {
                    Repeat => e.frequency = e.frequency.next(),
                    AllDay => e.all_day ^= true,
                    Color(c) => e.color = c,
                    SetAction(trigger) => e.action = trigger,
                    ChangeAction => {
                        e.action = match e.action {
                            Trigger::Notice => Trigger::Show(first_show),
                            Trigger::Show(_) => Trigger::Timer(
                                p.library
                                    .timers
                                    .first()
                                    .map(|t| t.id.clone())
                                    .unwrap_or_default(),
                            ),
                            Trigger::Timer(_) => Trigger::Next,
                            Trigger::Next => Trigger::Previous,
                            Trigger::Previous => Trigger::Clear,
                            Trigger::Clear => Trigger::Notice,
                        }
                    }
                    _ => unreachable!(),
                }
            }
            Dismiss => {}
        }
        p.refresh(&mut self.screen, tick);
        Ok(())
    }
}

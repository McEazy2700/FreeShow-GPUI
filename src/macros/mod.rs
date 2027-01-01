//! FreeShow action sequences. Project data is inert until the operator has
//! reviewed the expanded plan and explicitly armed a specific occurrence.
//! Trust belongs to this session and to the exact reviewed project objects.
use super::*;
use crate::action_history::{History, Source};
use edit::Edit;
use model::{Op, Plan, Run, Target, entries, rows};
use std::{collections::BTreeMap, sync::Weak};
mod controller;
pub(crate) use controller::Request as ApiRequest;
mod edit;
mod model;
pub(crate) mod output;
mod panel;
#[cfg(test)]
mod tests;
pub(crate) use model::immediate;

struct Revision {
    manifest: Option<Weak<V>>,
    shows: Vec<Weak<Show>>,
    overlays: Vec<Weak<V>>,
}
impl Revision {
    fn new(p: &Project) -> Self {
        Self {
            manifest: p.interchange_data.as_ref().map(Arc::downgrade),
            shows: p.shows.iter().map(Arc::downgrade).collect(),
            overlays: p
                .overlays
                .iter()
                .map(|c| Arc::downgrade(c.history_document()))
                .collect(),
        }
    }
    fn matches(&self, p: &Project) -> bool {
        self.manifest.as_ref().map(Weak::as_ptr) == p.interchange_data.as_ref().map(Arc::as_ptr)
            && self.overlays.len() == p.overlays.len()
            && self
                .overlays
                .iter()
                .zip(&p.overlays)
                .all(|(old, new)| old.as_ptr() == Arc::as_ptr(new.history_document()))
            && self.shows.len() == p.shows.len()
            && self
                .shows
                .iter()
                .zip(&p.shows)
                .all(|(old, new)| old.as_ptr() == Arc::as_ptr(new))
    }
}

#[derive(Clone, Debug)]
enum Button {
    Edit(Edit),
    Select(String),
    Palette(usize),
    Review(Target),
    Back,
    Arm,
    ArmOutput,
    AllowApi,
    RevokeApi(String),
    Play,
    Quick(Target),
    Unarm(Target),
    Delete,
    CancelDelete,
    Stop,
}
pub(super) struct Deck {
    pub(crate) history: History,
    window: AnyWindowHandle,
    name: Field,
    input: Field,
    selected: String,
    palette: usize,
    deleting: bool,
    notice: String,
    revision: Option<Revision>,
    review: Option<Arc<Plan>>,
    output_buttons: std::collections::BTreeSet<String>,
    armed: BTreeMap<Target, Arc<Plan>>,
    controller: controller::Access,
    running: Option<Run>,
    serial: u64,
    pub(super) dispatching: bool,
}
impl Deck {
    pub(super) fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self {
            history: History::default(),
            window: w.window_handle(),
            name: field("", "Action name", 1, w, cx),
            input: field("1", "Seconds, item number, name or ID", 1, w, cx),
            selected: String::new(),
            palette: 0,
            deleting: false,
            notice: String::new(),
            revision: None,
            review: None,
            output_buttons: Default::default(),
            armed: BTreeMap::new(),
            controller: controller::Access::default(),
            running: None,
            serial: 0,
            dispatching: false,
        }
    }
    pub(super) fn interrupt(&mut self) {
        self.serial = self.serial.wrapping_add(1);
        self.controller.running = None;
        if self.running.take().is_some() {
            self.notice = "Sequence interrupted".into();
        }
    }
    pub(super) fn disarm(&mut self) {
        self.interrupt();
        if !self.armed.is_empty() || self.controller.count() > 0 {
            self.notice = "Actions disarmed".into();
        }
        self.review = None;
        self.revision = None;
        self.armed.clear();
        self.stop_controller();
        self.output_buttons.clear();
        self.deleting = false;
    }
    fn current(&self, project: &Project) -> bool {
        self.revision.as_ref().is_some_and(|r| r.matches(project))
    }
}
impl Desk {
    pub(super) fn macro_guard(&mut self) {
        self.guard_controller();
        if self.page != "Actions" {
            self.macros.review = None;
            self.macros.deleting = false;
        }
        if !self.macros.dispatching
            && self.macros.armed.is_empty()
            && self.macros.controller.count() == 0
            && self.macros.review.is_none()
            && self.macros.running.is_none()
        {
            self.macros.revision = None;
        }
        if self.locked
            || matches!(self.page, "Edit" | "Timeline")
            || (self.macros.revision.is_some() && !self.macros.current(self.project()))
        {
            self.macros.disarm();
        }
    }
    pub(super) fn macro_cue(&mut self, n: usize, cx: &mut Context<Self>) {
        if self.macros.dispatching || self.timeline.dispatching {
            return;
        }
        self.macros.interrupt();
        let key = Target::Slide(self.selection.show, n);
        if let Some(plan) = self.macros.armed.get(&key).cloned()
            && let Err(err) = self.begin_macro(plan, Source::SlideSequence, cx)
        {
            self.macros.disarm();
            self.status = err.to_string();
        }
    }
    fn macro_select(&mut self, key: String, w: &mut Window, cx: &mut Context<Self>) {
        let name = string(&entries(self.project())[&key]["name"])
            .chars()
            .take(160)
            .collect::<String>();
        self.macros.selected = key;
        self.macros
            .name
            .update(cx, |f, cx| f.set_value(name, w, cx));
        self.macros.deleting = false;
        self.macros.review = None;
    }
    fn macro_button(
        &mut self,
        button: Button,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.macros.notice.clear();
        if matches!(button, Button::Stop) {
            self.macros.disarm();
            self.macros.notice = "Stopped and disarmed all sequences".into();
            return Ok(());
        }
        ensure!(
            self.page == "Actions" || matches!(button, Button::Quick(_)),
            "Open Actions first"
        );
        self.macro_guard();
        match button {
            Button::Edit(edit) => {
                ensure!(!self.locked, "Unlock output before editing actions");
                ensure!(
                    self.macros.running.is_none(),
                    "Stop the sequence before editing"
                );
                if matches!(edit, Edit::Delete) {
                    ensure!(self.macros.deleting, "Confirm removal first");
                }
                let name = value(&self.macros.name, cx);
                let input = value(&self.macros.input, cx);
                let (p, key) = edit::apply(
                    self.project(),
                    (self.selection.show, self.selection.cue),
                    &self.macros.selected,
                    edit,
                    &name,
                    &input,
                )?;
                self.macros.disarm();
                self.checkpoint();
                self.selection.project = p;
                if matches!(edit, Edit::Attach(_) | Edit::Bind(..)) {
                    self.changed(w, cx)
                } else {
                    self.writer.enqueue(self.project());
                }
                self.macro_select(key, w, cx);
                self.macros.notice = "Updated project • Review before arming".into();
            }
            Button::Select(key) => self.macro_select(key, w, cx),
            Button::Delete => self.macros.deleting = true,
            Button::CancelDelete => self.macros.deleting = false,
            Button::Palette(i) => self.macros.palette = i,
            Button::Review(target) => {
                ensure!(!self.locked, "Unlock output before reviewing");
                let plan = Plan::compile(self.project(), target)?;
                self.macros.revision = Some(Revision::new(self.project()));
                self.macros.review = Some(Arc::new(plan));
            }
            Button::Back => self.macros.review = None,
            Button::AllowApi => {
                ensure!(
                    !self.locked && self.macros.current(self.project()) && self.api_running(),
                    "Start the local API and review the action first"
                );
                self.macros.grant_controller(self.api_generation())?;
            }
            Button::RevokeApi(key) => self.macros.revoke_controller(&key),
            Button::Arm | Button::ArmOutput => {
                ensure!(
                    !self.locked && self.macros.current(self.project()),
                    "Project changed. Review again."
                );
                ensure!(
                    self.macros.armed.len() < 32
                        || self
                            .macros
                            .review
                            .as_ref()
                            .is_some_and(|p| self.macros.armed.contains_key(&p.target)),
                    "Disarm a sequence before adding more"
                );
                let plan = self
                    .macros
                    .review
                    .take()
                    .ok_or_else(|| anyhow::anyhow!("Review the steps first"))?;
                self.macros.notice = format!("Armed • {}", plan.name);
                if let Target::Button(id) = &plan.target {
                    if matches!(button, Button::ArmOutput) {
                        self.macros.output_buttons.insert(id.clone());
                        self.macros.notice = format!("Output clicks armed • {}", plan.name);
                    } else {
                        self.macros.output_buttons.remove(id);
                    }
                }
                self.macros.armed.insert(plan.target.clone(), plan);
            }
            Button::Unarm(target) => {
                self.macros.interrupt();
                if let Target::Button(id) = &target {
                    self.macros.output_buttons.remove(id);
                }
                self.macros.armed.remove(&target);
            }
            Button::Play => {
                let plan = self
                    .macros
                    .review
                    .take()
                    .ok_or_else(|| anyhow::anyhow!("Review the steps first"))?;
                self.begin_macro(plan, Source::Sequence, cx)?;
            }
            Button::Quick(target) => {
                let plan = self
                    .macros
                    .armed
                    .get(&target)
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("Review and arm this button again"))?;
                self.begin_macro(plan, Source::Functions, cx)?;
            }
            Button::Stop => {}
        }
        Ok(())
    }
    fn begin_macro(
        &mut self,
        plan: Arc<Plan>,
        source: Source,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(
            !self.locked && !matches!(self.page, "Edit" | "Timeline"),
            "Actions are unavailable in this view or while locked"
        );
        ensure!(
            self.macros.current(self.project()),
            "Project changed. Review the action again."
        );
        self.macros.interrupt();
        self.macros.running = Some(Run::new(plan, Instant::now(), source));
        let serial = self.macros.serial;
        let window = self.macros.window;
        // A single operation per turn keeps Stop reachable, even if a
        // document contains many adjacent zero-delay steps. No idle polling.
        cx.spawn(async move |this, cx| {
            let mut delay = Duration::from_millis(1);
            loop {
                Timer::after(delay).await;
                let next = window
                    .update(cx, |_, w, cx| {
                        this.update(cx, |d, cx| d.macro_tick(serial, Instant::now(), w, cx))
                            .ok()
                            .flatten()
                    })
                    .ok()
                    .flatten();
                let Some(wait) = next else { break };
                delay = wait;
            }
        })
        .detach();
        Ok(())
    }
    fn macro_tick(
        &mut self,
        serial: u64,
        now: Instant,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Duration> {
        if serial != self.macros.serial {
            return None;
        }
        self.macro_guard();
        let mut run = self.macros.running.take()?;
        if now < run.due {
            let delay = run
                .due
                .saturating_duration_since(now)
                .min(Duration::from_millis(250));
            self.macros.running = Some(run);
            return Some(delay);
        }
        let step = run.advance(now);
        if let Some(op) = step
            && !matches!(op, Op::Wait(_))
        {
            self.macros.dispatching = true;
            let result = if let Op::Variable(data) = &op {
                let result = self.run_macro_variable(data);
                if result.is_ok() {
                    // This reviewed step changed only the variable table.
                    self.macros.revision = Some(Revision::new(self.project()));
                }
                result
            } else {
                op.command(self.project(), self.selection.show)
                    .and_then(|action| self.apply_control(action, w, cx))
            };
            self.macros.dispatching = false;
            if let Err(e) = result {
                self.macros.disarm();
                self.status = format!("Action stopped at step {} • {e}", run.next);
                self.macros.notice = self.status.clone();
                self.sync(cx);
                return None;
            }
            self.macros
                .history
                .step(run.source, run.plan.steps[run.next - 1].action);
        }
        if run.complete(now) {
            self.macros.controller.running = None;
            self.macros.notice = format!("Completed • {}", run.plan.name);
            self.sync(cx);
            return None;
        }
        let delay = run
            .due
            .saturating_duration_since(now)
            .clamp(Duration::from_millis(12), Duration::from_millis(250));
        if self.macros.serial == serial {
            self.macros.running = Some(run);
        }
        self.sync(cx);
        Some(delay)
    }
}

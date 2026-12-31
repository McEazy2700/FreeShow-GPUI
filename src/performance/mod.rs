//! The performance monitor is an operator-only page. Counter reads run
//! off the UI thread on the existing one-second clock. No idle polling,
//! extra output frames, disk logs or outbound data.
use crate::Desk;
use gpui::Context;
use std::{
    collections::VecDeque,
    sync::Arc,
    time::{Duration, Instant},
};
pub(crate) mod frames;
mod process;
#[cfg(test)]
mod tests;
mod view;

const CAPACITY: usize = 300;

#[derive(Clone, Copy, Debug)]
pub(crate) enum Action {
    Pause,
    Reset,
    Range(bool),
    Move(i32),
}

#[derive(Clone, Copy, Debug, Default)]
struct Sample {
    cpu: Option<f64>,
    memory: Option<u64>,
    peak: Option<u64>,
    read: Option<f64>,
    written: Option<f64>,
    resources: Option<u64>,
    cadence: Option<[f64; 3]>,
    ui_mean_ms: Option<f64>,
    ui_max_ms: Option<f64>,
}

#[derive(Clone, Copy)]
struct Reading {
    at: Instant,
    counters: process::Counters,
}

impl Sample {
    fn collect(previous: Option<Reading>, current: Reading, frames: frames::Counts) -> Self {
        let values = current.counters;
        let mut result = Self {
            memory: values.resident,
            peak: values.peak,
            resources: values.resources,
            ..Default::default()
        };
        let Some(old) = previous else {
            return result;
        };
        let elapsed = current.at.saturating_duration_since(old.at).as_secs_f64();
        if elapsed < 0.1 {
            return result;
        }
        let rate = |a: Option<u64>, b: Option<u64>| Some(b?.checked_sub(a?)? as f64 / elapsed);
        // Keep the conventional process scale: a fully used logical core
        // contributes 100%. A multi-threaded decode can legitimately exceed it.
        result.cpu = rate(old.counters.cpu_ns, values.cpu_ns).map(|n| n / 10_000_000.);
        result.read = rate(old.counters.read, values.read);
        result.written = rate(old.counters.written, values.written);
        result.cadence =
            Some([frames.operator, frames.audience, frames.stage].map(|n| n as f64 / elapsed));
        if frames.operator > 0 {
            result.ui_mean_ms =
                Some(frames.total_ui.as_secs_f64() * 1000. / frames.operator as f64);
            result.ui_max_ms = Some(frames.longest_ui.as_secs_f64() * 1000.);
        }
        result
    }
}

#[derive(Default)]
pub(crate) struct Panel {
    opened: bool,
    paused: bool,
    long: bool,
    cursor: usize,
    generation: u64,
    pending: bool,
    previous: Option<Reading>,
    history: Arc<VecDeque<Sample>>,
}
impl Panel {
    fn active(&self) -> bool {
        self.opened && !self.paused
    }
    fn range(&self) -> usize {
        if self.long { CAPACITY } else { 60 }
    }
    fn last_cursor(&self) -> usize {
        self.history.len().min(self.range()).saturating_sub(1)
    }
    fn refresh(&mut self, clear: bool) {
        self.generation = self.generation.wrapping_add(1);
        self.cursor = 0;
        self.pending = false;
        self.previous = None;
        if clear {
            Arc::make_mut(&mut self.history).clear();
        }
        frames::listen(self.active());
    }
    fn guard(&mut self, opened: bool) {
        if self.opened == opened {
            return;
        }
        self.opened = opened;
        self.paused = false;
        self.refresh(true);
    }
    pub(crate) fn command(&mut self, action: Action) {
        if !self.opened {
            return;
        }
        match action {
            Action::Pause => {
                self.paused = !self.paused;
                self.refresh(false);
            }
            Action::Reset => self.refresh(true),
            Action::Range(long) => {
                self.long = long;
                self.cursor = self.cursor.min(self.last_cursor());
            }
            Action::Move(delta) if self.paused => {
                self.cursor = self
                    .cursor
                    .saturating_add_signed(delta as isize)
                    .min(self.last_cursor());
            }
            Action::Move(_) => {}
        }
    }
    fn inspect(&mut self, fraction: f32) -> bool {
        if !self.opened || self.history.is_empty() || !fraction.is_finite() {
            return false;
        }
        let previous = (self.paused, self.cursor);
        if !self.paused {
            self.command(Action::Pause);
        }
        let slots = (self.range() - 1) as f32;
        self.cursor =
            (((1. - fraction.clamp(0., 1.)) * slots).round() as usize).min(self.last_cursor());
        previous != (self.paused, self.cursor)
    }
    fn request(&mut self, now: Instant) -> Option<u64> {
        if !self.active()
            || self.pending
            || self
                .previous
                .is_some_and(|r| now.saturating_duration_since(r.at) < Duration::from_millis(700))
        {
            return None;
        }
        self.pending = true;
        Some(self.generation)
    }
    fn receive(&mut self, generation: u64, measurement: Reading) -> bool {
        if !self.pending || !self.active() || generation != self.generation {
            return false;
        }
        self.pending = false;
        let sample = Sample::collect(
            self.previous.replace(measurement),
            measurement,
            frames::take(),
        );
        let history = Arc::make_mut(&mut self.history);
        if history.len() == CAPACITY {
            history.pop_front();
        }
        history.push_back(sample);
        true
    }
}

impl Desk {
    pub(crate) fn performance_guard(&mut self, cx: &mut Context<Self>) {
        self.performance.guard(self.page == "Performance");
        if self.performance.active() && self.performance.previous.is_none() {
            self.performance_tick(cx);
        }
    }
    pub(crate) fn performance_tick(&mut self, cx: &mut Context<Self>) {
        if self.page != "Performance" {
            self.performance.guard(false);
            return;
        }
        let Some(generation) = self.performance.request(Instant::now()) else {
            return;
        };
        let task = cx.background_executor().spawn(async move {
            let counters = process::sample();
            Reading {
                at: Instant::now(),
                counters,
            }
        });
        cx.spawn(async move |this, cx| {
            let sample = task.await;
            let _ = this.update(cx, |d, cx| {
                if d.page == "Performance" && d.performance.receive(generation, sample) {
                    // Never use Desk::sync here; that would notify output
                    // windows and perturb the cadence under observation.
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

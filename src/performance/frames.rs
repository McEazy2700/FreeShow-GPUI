//! All GPUI render callbacks run on the foreground thread. Count work that
//! is already happening, without scheduling animation frames or reading pixels.
use std::{
    cell::Cell,
    sync::OnceLock,
    time::{Duration, Instant},
};

static START: OnceLock<Instant> = OnceLock::new();
static FIRST: OnceLock<Duration> = OnceLock::new();
pub(crate) fn startup() {
    START.get_or_init(Instant::now);
}
pub(super) fn first() -> Option<Duration> {
    FIRST.get().copied()
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Counts {
    pub operator: u64,
    pub audience: u64,
    pub stage: u64,
    pub total_ui: Duration,
    pub longest_ui: Duration,
}
thread_local! {
    static RUNNING:Cell<Option<Counts>>=const{Cell::new(None)};
}
pub(super) fn listen(enabled: bool) {
    RUNNING.set(enabled.then(Counts::default));
}
pub(super) fn take() -> Counts {
    let Some(interval) = RUNNING.get() else {
        return Counts::default();
    };
    RUNNING.set(Some(Counts::default()));
    interval
}

#[must_use]
pub(crate) struct Build(Option<Instant>);
pub(crate) fn operator() -> Option<Build> {
    if RUNNING.get().is_some() {
        Some(Build(Some(Instant::now())))
    } else if FIRST.get().is_none() {
        Some(Build(None))
    } else {
        None
    }
}
impl Drop for Build {
    fn drop(&mut self) {
        if let Some(start) = self.0
            && let Some(mut frame) = RUNNING.get()
        {
            let elapsed = start.elapsed();
            frame.operator = frame.operator.saturating_add(1);
            frame.total_ui = frame.total_ui.saturating_add(elapsed);
            frame.longest_ui = frame.longest_ui.max(elapsed);
            RUNNING.set(Some(frame));
        }
        if FIRST.get().is_none()
            && let Some(start) = START.get()
        {
            let _ = FIRST.set(start.elapsed());
        }
    }
}

#[inline]
pub(crate) fn output(stage: bool) {
    if let Some(mut frame) = RUNNING.get() {
        if stage {
            frame.stage = frame.stage.saturating_add(1);
        } else {
            frame.audience = frame.audience.saturating_add(1);
        }
        RUNNING.set(Some(frame));
    }
}

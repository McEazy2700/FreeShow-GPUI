use super::{
    Action, Panel, Reading, Sample, frames,
    process::{Counters, sample},
    view::Graph,
};
use crate::{Cmd, Desk};
use gpui::{Context, Window};
use std::time::{Duration, Instant};

#[test]
fn disabled_and_paused_monitors_collect_nothing_and_discard_late_results() {
    let mut p = Panel::default();
    let at = Instant::now();
    assert_eq!(p.request(at), None);
    p.guard(true);
    let first = p.request(at).unwrap();
    assert!(p.request(at).is_none());
    p.command(Action::Pause);
    assert!(p.request(at).is_none());
    p.command(Action::Pause);
    let current = p.request(at).unwrap();
    let m = Reading {
        at,
        counters: Counters::default(),
    };
    assert!(!p.receive(first, m));
    assert!(p.receive(current, m));
    assert_eq!(p.history.len(), 1);
    assert!(p.request(at + Duration::from_millis(100)).is_none());
    let old = p.request(at + Duration::from_secs(1)).unwrap();
    p.guard(false);
    assert!(p.history.is_empty());
    assert!(!p.receive(old, m));
    assert!(p.request(at + Duration::from_secs(2)).is_none());
}

#[test]
fn actual_elapsed_time_and_multicore_cpu_usage_are_preserved() {
    let at = Instant::now();
    let start = Reading {
        at,
        counters: Counters {
            cpu_ns: Some(1_000_000),
            read: Some(12),
            written: Some(14),
            ..Default::default()
        },
    };
    let current = Reading {
        at: at + Duration::from_secs(2),
        counters: Counters {
            cpu_ns: Some(3_001_000_000),
            read: Some(4012),
            written: Some(114),
            resident: Some(400),
            peak: Some(500),
            resources: Some(8),
        },
    };
    let frame = frames::Counts {
        operator: 4,
        audience: 8,
        stage: 18,
        total_ui: Duration::from_millis(12),
        longest_ui: Duration::from_millis(6),
    };
    let s = Sample::collect(Some(start), current, frame);
    assert_eq!(s.cpu, Some(150.));
    assert_eq!(s.read, Some(2000.));
    assert_eq!(s.written, Some(50.));
    assert_eq!(s.cadence, Some([2., 4., 9.]));
    assert_eq!(s.ui_mean_ms, Some(3.));
    assert_eq!(s.ui_max_ms, Some(6.));
    assert_eq!(s.memory, Some(400));
    assert_eq!(s.peak, Some(500));
    assert_eq!(s.resources, Some(8));
}

#[test]
fn missing_counters_and_restarted_clocks_do_not_produce_fabricated_rates() {
    let at = Instant::now();
    let first = Reading {
        at,
        counters: Counters {
            cpu_ns: Some(10),
            read: Some(50),
            ..Default::default()
        },
    };
    let next = Reading {
        at: at + Duration::from_secs(1),
        counters: Counters {
            cpu_ns: Some(3),
            read: Some(5),
            ..Default::default()
        },
    };
    assert_eq!(Sample::collect(None, first, Default::default()).cpu, None);
    assert_eq!(
        Sample::collect(Some(next), first, Default::default()).cadence,
        None
    );
    let s = Sample::collect(Some(first), next, Default::default());
    assert_eq!(
        (s.cpu, s.read, s.written, s.memory),
        (None, None, None, None)
    );
    assert_eq!(s.cadence, Some([0.; 3]));
    assert_eq!(s.ui_mean_ms, None);
    for graph in [Graph::Cpu, Graph::Frames, Graph::Memory, Graph::Io] {
        assert!(graph.ceiling(f64::NAN) > 0.);
        assert!(graph.ceiling(765432.1) >= 765432.1);
    }
}

#[test]
fn bounded_rolling_history_and_pause_cursor_do_not_cross_a_reset() {
    let base = Instant::now();
    let mut p = Panel::default();
    p.guard(true);
    for i in 0..315 {
        let at = base + Duration::from_secs(i);
        let key = p.request(at).unwrap();
        let data = Reading {
            at,
            counters: Counters {
                resident: Some(i),
                ..Default::default()
            },
        };
        assert!(p.receive(key, data));
    }
    assert_eq!(p.history.len(), 300);
    assert_eq!(p.history[0].memory, Some(15));
    p.command(Action::Pause);
    p.command(Action::Move(9999));
    assert_eq!(p.cursor, 59);
    p.command(Action::Range(true));
    p.command(Action::Move(9999));
    assert_eq!(p.cursor, 299);
    p.command(Action::Move(-5));
    assert_eq!(p.cursor, 294);
    p.command(Action::Reset);
    assert!(p.history.is_empty());
    assert_eq!(p.cursor, 0);
    assert!(!p.active());
    p.guard(false);
}

#[test]
fn frame_counting_uses_real_render_callbacks_only() {
    frames::listen(false);
    frames::output(false);
    frames::listen(true);
    frames::output(false);
    frames::output(true);
    frames::output(true);
    drop(frames::operator());
    let c = frames::take();
    assert_eq!([c.operator, c.audience, c.stage], [1, 1, 2]);
    assert_eq!(frames::take().audience, 0);
    frames::listen(false);
    frames::output(true);
    assert_eq!(frames::take().stage, 0);
}

#[test]
#[cfg(any(windows, target_os = "linux"))]
fn native_current_process_counters_are_monotonic() {
    let a = sample();
    let b = sample();
    assert!(b.cpu_ns.unwrap() >= a.cpu_ns.unwrap());
    assert!(b.resident.unwrap() > 0);
    assert!(b.peak.unwrap() >= b.resident.unwrap());
    assert!(b.resources.unwrap() > 0);
}

impl Desk {
    pub(crate) fn performance_ready(&self) -> bool {
        self.performance.history.len() >= 2
    }
    pub(crate) fn exercise_performance(
        &mut self,
        step: usize,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let position = self.screen.position.clone();
        match step {
            0 => {
                self.handle(Cmd::Page("Settings"), w, cx);
                assert!(!self.performance.active());
                self.handle(Cmd::Page("Performance"), w, cx);
                assert!(self.performance.active());
            }
            1 => {
                assert_eq!(self.page, "Performance");
                assert!(frames::first().is_some());
                let sample = self.performance.history.back().unwrap();
                assert!(sample.cadence.is_some());
                #[cfg(any(windows, target_os = "linux"))]
                assert!(sample.cpu.is_some() && sample.memory.is_some());
                self.handle(Cmd::Performance(Action::Pause), w, cx);
                self.handle(Cmd::Performance(Action::Range(true)), w, cx);
                self.handle(Cmd::Performance(Action::Move(1)), w, cx);
                assert_eq!(self.performance.cursor, 1);
            }
            2 => {
                self.handle(Cmd::Performance(Action::Reset), w, cx);
                assert!(self.performance.history.is_empty());
                self.handle(Cmd::Performance(Action::Pause), w, cx);
                self.handle(Cmd::Page("Show"), w, cx);
                assert!(!self.performance.active() && !self.performance.pending);
            }
            _ => unreachable!(),
        }
        assert_eq!(self.screen.position, position);
    }
}

#[test]
fn inspecting_a_plot_pauses_sampling_and_picks_the_nearest_visible_reading() {
    let mut p = Panel::default();
    assert!(!p.inspect(0.5));
    p.guard(true);
    let start = Instant::now();
    for i in 0..15 {
        let at = start + Duration::from_secs(i);
        let generation = p.request(at).unwrap();
        assert!(p.receive(
            generation,
            Reading {
                at,
                counters: Default::default()
            }
        ));
    }
    let generation = p.request(start + Duration::from_secs(16)).unwrap();
    assert!(p.inspect(1.));
    assert!(p.paused);
    assert_eq!(p.cursor, 0);
    assert!(!p.receive(
        generation,
        Reading {
            at: start,
            counters: Default::default()
        }
    ));
    assert!(p.inspect(1. - 3. / 59.));
    assert_eq!(p.cursor, 3);
    assert!(p.inspect(-1.));
    assert_eq!(p.cursor, 14);
    assert!(!p.inspect(f32::NAN));
    assert!(!p.inspect(0.));
    p.guard(false);
}

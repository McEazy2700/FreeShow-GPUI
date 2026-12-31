use super::{Panel, Sample, frames, process};
use crate::{Cmd, Desk, col, locale::tr, row, theme::chrome, ui::button};
use gpui::{
    Bounds, Context, Div, FontWeight, MouseButton, MouseDownEvent, MouseMoveEvent, PathBuilder,
    canvas, div, fill, point, prelude::*, px, rgb, size,
};
use std::{cell::Cell, rc::Rc};

const MUTED: u32 = 0xbcbccc;
const BLUE: u32 = 0x66b5ff;
const GREEN: u32 = 0x45d0ae;
const AMBER: u32 = 0xf9bc67;
const PINK: u32 = 0xff82c3;

fn faint(label: impl Into<String>) -> Div {
    div()
        .text_size(px(12.))
        .text_color(chrome(MUTED))
        .child(label.into())
}
fn bytes(value: f64) -> String {
    let mut n = value;
    for unit in ["B", "KiB", "MiB", "GiB"] {
        if n < 1024. || unit == "GiB" {
            return if unit == "B" {
                format!("{n:.0} {unit}")
            } else {
                format!("{n:.1} {unit}")
            };
        }
        n /= 1024.;
    }
    String::new()
}
fn fmt<T>(value: Option<T>, format: impl FnOnce(T) -> String) -> String {
    value.map_or_else(|| "—".to_owned(), format)
}

#[derive(Clone, Copy)]
pub(super) enum Graph {
    Cpu,
    Memory,
    Frames,
    Io,
}
impl Graph {
    fn title(self) -> &'static str {
        match self {
            Self::Cpu => "Process CPU",
            Self::Memory => "Resident memory",
            Self::Frames => "Redraws per second",
            Self::Io => "Process I/O",
        }
    }
    fn scales(self) -> &'static [(u32, &'static str)] {
        match self {
            Self::Cpu => &[(GREEN, "")],
            Self::Memory => &[(BLUE, "")],
            Self::Frames => &[(PINK, "UI"), (BLUE, "Audience"), (AMBER, "Stage")],
            Self::Io => &[(GREEN, "Read"), (AMBER, "Write")],
        }
    }
    fn values(self, s: &Sample) -> [Option<f64>; 3] {
        match self {
            Self::Cpu => [s.cpu, None, None],
            Self::Memory => [s.memory.map(|n| n as f64), None, None],
            Self::Frames => s.cadence.map_or([None; 3], |v| v.map(Some)),
            Self::Io => [s.read, s.written, None],
        }
    }
    fn format(self, n: f64) -> String {
        match self {
            Self::Cpu => format!("{n:.1}%"),
            Self::Memory => bytes(n),
            Self::Frames => format!("{n:.1}"),
            Self::Io => format!("{}/s", bytes(n)),
        }
    }
    pub(super) fn ceiling(self, n: f64) -> f64 {
        let base = match self {
            Self::Cpu => 10.,
            Self::Memory => 16777216.,
            Self::Frames => 5.,
            Self::Io => 1024.,
        };
        if !n.is_finite() || n < base {
            return base;
        }
        let amount = 10_f64.powf(n.log10().floor()) / 2.;
        (n / amount).ceil() * amount
    }
}

impl Panel {
    fn latest(&self) -> Sample {
        self.history
            .iter()
            .rev()
            .nth(self.cursor)
            .copied()
            .unwrap_or_default()
    }
    fn graph(&self, kind: Graph, cx: &Context<Desk>) -> Div {
        let history = self.history.clone();
        let range = self.range();
        let current = self.latest();
        let cursor = self.cursor;
        let high = history
            .iter()
            .rev()
            .take(range)
            .flat_map(|s| kind.values(s))
            .flatten()
            .fold(0., f64::max);
        let ceiling = kind.ceiling(high);
        let scales = kind.scales();
        let mut legend = row().gap_2().flex_wrap().text_size(px(12.));
        for ((color, name), v) in scales.iter().zip(kind.values(&current)) {
            let value = fmt(v, |n| kind.format(n));
            legend = legend.child(
                div()
                    .text_color(rgb(*color))
                    .font_weight(FontWeight::BOLD)
                    .child(if name.is_empty() {
                        value
                    } else {
                        format!("{name} {value}")
                    }),
            );
        }
        let detail = match kind {
            Graph::Cpu => "100% means one fully occupied CPU core.".to_owned(),
            Graph::Memory => format!(
                "Peak since launch  {}",
                fmt(current.peak, |v| bytes(v as f64))
            ),
            Graph::Frames => "Totals across open windows in each group.".into(),
            Graph::Io => "Bytes transferred, including non-disk I/O.".into(),
        };
        let area = Rc::new(Cell::new(Bounds::default()));
        let down = area.clone();
        let drag = area.clone();
        let plot = canvas(
            move |bounds, _, _| area.set(bounds),
            move |b, _, win, _| {
                let w = (f32::from(b.size.width) - 6.).max(1.);
                let h = (f32::from(b.size.height) - 8.).max(1.);
                let point_at = |x: f32, y: f32| b.origin + point(px(x + 3.), px(y + 4.));
                let slot = |i: usize| w * (1. - i as f32 / (range - 1) as f32);
                for n in 0..=3 {
                    let top = point_at(0., h * n as f32 / 3.);
                    win.paint_quad(fill(
                        Bounds::new(top, size(px(w), px(1.))),
                        chrome(0x343949),
                    ));
                }
                if history.is_empty() {
                    return;
                }
                if cursor > 0 {
                    win.paint_quad(fill(
                        Bounds::new(point_at(slot(cursor), 0.), size(px(1.), px(h))),
                        chrome(MUTED),
                    ));
                }
                for (channel, &(ink, _)) in scales.iter().enumerate() {
                    let mut path = PathBuilder::stroke(px(1.8));
                    let mut started = false;
                    let mut segments = false;
                    let mut dot = None;
                    for (i, s) in history.iter().rev().take(range).enumerate() {
                        let Some(v) = kind.values(s)[channel] else {
                            started = false;
                            continue;
                        };
                        let y = h * (1. - (v / ceiling).clamp(0., 1.) as f32);
                        let p = point_at(slot(i), y);
                        if started {
                            path.line_to(p);
                            segments = true;
                        } else {
                            path.move_to(p);
                            started = true;
                        }
                        if i == cursor {
                            dot = Some(point_at(slot(i) - 2., y - 2.));
                        }
                    }
                    if segments && let Ok(path) = path.build() {
                        win.paint_path(path, rgb(ink));
                    }
                    if let Some(dot) = dot {
                        win.paint_quad(fill(Bounds::new(dot, size(px(4.), px(4.))), rgb(ink)));
                    }
                }
            },
        )
        .w_full()
        .h(px(72.));
        col()
            .flex_1()
            .min_w_0()
            .rounded_md()
            .p_2()
            .gap_1()
            .bg(chrome(0x242832))
            .child(
                row()
                    .justify_between()
                    .child(div().font_weight(FontWeight::BOLD).child(kind.title()))
                    .child(faint(kind.format(ceiling))),
            )
            .child(legend)
            .child(
                div()
                    .rounded_sm()
                    .bg(chrome(0x191923))
                    .child(plot)
                    .cursor_crosshair()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |d, e: &MouseDownEvent, _, cx| {
                            let bounds = down.get();
                            let fraction = (f32::from(e.position.x - bounds.origin.x) - 3.)
                                / (f32::from(bounds.size.width) - 6.).max(1.);
                            if d.performance.inspect(fraction) {
                                cx.notify();
                            }
                        }),
                    )
                    .on_mouse_move(cx.listener(move |d, e: &MouseMoveEvent, _, cx| {
                        let bounds = drag.get();
                        if e.pressed_button == Some(MouseButton::Left)
                            && bounds.contains(&e.position)
                        {
                            let fraction = (f32::from(e.position.x - bounds.origin.x) - 3.)
                                / (f32::from(bounds.size.width) - 6.).max(1.);
                            if d.performance.inspect(fraction) {
                                cx.notify();
                            }
                        }
                    })),
            )
            .child(faint(detail))
    }
}

impl Desk {
    fn performance_features(&self) -> Div {
        let mut windows = [0usize; 2];
        for (i, output) in self.outputs.iter().enumerate() {
            if output.is_some() {
                windows[usize::from(self.displays.is_stage(i))] += 1;
            }
        }
        let mut features = vec![
            format!("Audience  {}", windows[0]),
            format!("Stage  {}", windows[1]),
        ];
        for (active, label) in [
            (self.decoder.is_some(), "Video loaded"),
            (self.live.running(), "Capture"),
            (self.player.0.is_some() || self.player.1.running(), "Audio"),
            (self.screen.effect.is_some(), "Effects"),
            (self.screen.scenes.active(), "Scenes"),
            (
                self.screen.timer.is_some() || self.screen.named_timer.is_some(),
                "Timer",
            ),
            (self.remote.is_some(), "Remote server"),
        ] {
            if active {
                features.push(label.into());
            }
        }
        row()
            .flex_wrap()
            .gap_1()
            .children(features.into_iter().map(|name| {
                div()
                    .rounded_sm()
                    .px_2()
                    .py_1()
                    .text_size(px(12.))
                    .bg(chrome(0x2f3542))
                    .child(name)
            }))
    }
    pub(crate) fn performance_panel(&self, main: Div, width: f32, cx: &Context<Self>) -> Div {
        use super::Action::*;
        let p = &self.performance;
        let current = p.latest();
        let control = |label: &'static str, a| button(cx, "", tr(label), Cmd::Performance(a));
        let mut controls = row()
            .gap_1()
            .flex_wrap()
            .child(control(if p.paused { "Resume" } else { "Pause" }, Pause).bg(chrome(0x493047)))
            .child(control("Reset", Reset))
            .child(control("1 min", Range(false)).when(!p.long, |d| d.bg(chrome(0x343949))))
            .child(control("5 min", Range(true)).when(p.long, |d| d.bg(chrome(0x343949))));
        if !p.paused {
            controls = controls.child(faint("Click a plot to pause and inspect a sample."));
        } else if !p.history.is_empty() {
            controls = controls
                .child(control("Older", Move(1)))
                .child(control("Newer", Move(-1)))
                .child(faint(format!(
                    "Sample {} of {}",
                    p.history.len() - p.cursor,
                    p.history.len()
                )));
        }
        let mut list = col()
            .size_full()
            .id("performance-scroll")
            .overflow_y_scroll()
            .p_3()
            .gap_2()
            .child(
                row()
                    .flex_wrap()
                    .gap_2()
                    .child(button(cx, "back", tr("Settings"), Cmd::Page("Settings")))
                    .child(
                        div()
                            .text_size(px(18.))
                            .font_weight(FontWeight::BOLD)
                            .child("Performance"),
                    )
                    .child(
                        div()
                            .text_color(rgb(if p.paused { AMBER } else { GREEN }))
                            .child(if p.paused { "Paused" } else { "Live" }),
                    ),
            )
            .child(controls)
            .child(self.performance_features());
        for graphs in [[Graph::Cpu, Graph::Memory], [Graph::Frames, Graph::Io]] {
            if width >= 590. {
                list = list.child(
                    div()
                        .flex()
                        .flex_row()
                        .w_full()
                        .flex_none()
                        .gap_2()
                        .children(graphs.map(|kind| p.graph(kind, cx))),
                );
            } else {
                for graph in graphs {
                    list = list.child(p.graph(graph, cx).flex_none().w_full());
                }
            }
        }
        let millis = |v: f64| format!("{v:.2} ms");
        let metrics = [
            (
                "First UI build",
                fmt(frames::first(), |d| millis(d.as_secs_f64() * 1000.)),
            ),
            ("Mean UI build", fmt(current.ui_mean_ms, millis)),
            ("Longest UI build", fmt(current.ui_max_ms, millis)),
            (process::RESOURCE, fmt(current.resources, |v| v.to_string())),
        ];
        list = list.child(row().flex_wrap().gap_3().children(metrics.into_iter().map(
            |(label, value)| {
                col()
                    .gap_1()
                    .child(faint(label))
                    .child(div().font_weight(FontWeight::BOLD).child(value))
            },
        )));
        list=list.child(faint("Redraws count GPUI view builds. A static slide can stay visible at zero redraws. Build times exclude GPU presentation."))
            .child(faint("Samples stay in memory while this page is open. Each graph spans the latest 60 or 300 samples, about one per second. A dash means no measurement."));
        main.child(list)
    }
}

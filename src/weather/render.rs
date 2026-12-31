use super::{
    Weather,
    model::{number, temperature},
};
use crate::{Desk, Layer, col, row};
use chrono::Local;
use gpui::{prelude::*, *};
use std::time::{Duration, Instant};

// The hour can change on a frozen slide. Subscribe only windows that
// actually paint forecast cards and never download during a redraw.
#[derive(Default)]
struct Viewers(Vec<EntityId>, Option<Instant>);
impl Global for Viewers {}
impl Desk {
    pub(crate) fn weather_tick(&self, cx: &mut App) {
        if cx.try_global::<Viewers>().is_none() {
            return;
        }
        let viewers = cx.global_mut::<Viewers>();
        if viewers
            .1
            .is_none_or(|t| t.elapsed() < Duration::from_secs(60))
        {
            return;
        }
        viewers.1 = None;
        for id in std::mem::take(&mut viewers.0) {
            cx.notify(id);
        }
    }
}
impl Weather {
    pub(crate) fn render(&self, layer: &Layer, view: Div, width: f32) -> Div {
        let Some(data) = &self.forecast else {
            return view;
        };
        let scale = width / 1920.;
        let w = layer.bounds[2] * scale;
        let h = layer.bounds[3] * scale;
        if w < 1. || h < 1. {
            return view;
        }
        let slots = data.slots(Local::now(), self.long);
        if slots.is_empty() {
            return view;
        }
        let step = w / slots.len() as f32;
        let size = self.size as f32 / 100.;
        let text = (scale * layer.size * size).min(step * 0.175).min(h * 0.167);
        let icon = (scale * 280. * size)
            .min(step * 0.89)
            .min((h - text * 3.37).max(0.));
        let ink = rgb(layer.fg);
        let caption = (text * 0.38).min(w / 27.);
        let line = |s: String, n: f32| {
            div()
                .whitespace_nowrap()
                .text_size(px(n.max(0.5)))
                .line_height(px(n * 1.18))
                .child(s)
        };
        let mut cards = row().w_full().justify_between().h(px(h - caption * 1.55));
        for (label, p) in slots {
            let weather = Symbol::read(&p.3);
            let speed =
                p.2.map(|v| format!("{} m/s", number(v)))
                    .unwrap_or_else(|| "—".to_owned());
            cards = cards.child(
                col()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .w(px(step))
                    .overflow_hidden()
                    .child(line(label, text * 0.78))
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |b, _, win, cx| {
                                let watcher = cx.default_global::<Viewers>();
                                let id = win.current_view();
                                if watcher.0.len() < 64 && !watcher.0.contains(&id) {
                                    watcher.0.push(id);
                                }
                                watcher.1.get_or_insert_with(Instant::now);
                                weather.paint(b, win);
                            },
                        )
                        .size(px(icon))
                        .flex_none(),
                    )
                    .child(line(temperature(p.1, self.fahrenheit), text))
                    .child(line(speed, text * 0.49)),
            );
        }
        view.overflow_hidden()
            .text_color(ink)
            .font_family(".SystemUIFont")
            .child(
                col()
                    .absolute()
                    .size_full()
                    .items_center()
                    .justify_center()
                    .child(cards)
                    .child(line(data.credit(), caption).opacity(0.73)),
            )
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Precip {
    None,
    Rain,
    Snow,
    Sleet,
}
#[derive(Clone, Copy, Debug)]
pub(super) struct Symbol {
    night: bool,
    sun: bool,
    cloud: bool,
    fog: bool,
    thunder: bool,
    precip: Precip,
    heavy: bool,
}
impl Symbol {
    pub(super) fn read(code: &str) -> Self {
        let precip = if code.contains("snow") {
            Precip::Snow
        } else if code.contains("sleet") {
            Precip::Sleet
        } else if code.contains("rain") {
            Precip::Rain
        } else {
            Precip::None
        };
        Self {
            night: code.ends_with("_night") || code.ends_with("_polartwilight"),
            sun: code.starts_with("clear")
                || code.starts_with("fair")
                || code.starts_with("partly")
                || code.contains("showers"),
            cloud: code.contains("cloudy") || code.starts_with("fair") || precip != Precip::None,
            fog: code.starts_with("fog"),
            thunder: code.contains("thunder"),
            precip,
            heavy: code.starts_with("heavy"),
        }
    }
    // Original vector artwork. Symbol names select geometry only. No SVG,
    // attachment path or URL from an imported weather object is loaded.
    fn paint(self, b: Bounds<Pixels>, win: &mut Window) {
        let scale = f32::from(b.size.width.min(b.size.height)) / 100.;
        if scale <= 0.01 {
            return;
        }
        let pos = |x: f32, y: f32| b.origin + point(px(x * scale), px(y * scale));
        let rect = |win: &mut Window, x: f32, y: f32, w: f32, h: f32, color: u32| {
            let area = Bounds::from_corners(pos(x, y), pos(x + w, y + h));
            win.paint_quad(fill(area, rgb(color)).corner_radii(px(0.5 * scale * w.min(h))));
        };
        let disc = |win: &mut Window, x: f32, y: f32, r: f32, c: u32| {
            rect(win, x - r, y - r, 2. * r, 2. * r, c)
        };
        let line = |win: &mut Window, a: f32, d: f32, x: f32, y: f32, width: f32, color: u32| {
            let mut path = PathBuilder::stroke(px(width * scale));
            path.move_to(pos(a, d));
            path.line_to(pos(x, y));
            if let Ok(p) = path.build() {
                win.paint_path(p, rgb(color));
            }
        };
        if self.sun {
            let (x, y, r) = if self.cloud {
                (35., 36., 17.)
            } else {
                (50., 50., 24.)
            };
            if self.night {
                disc(win, x, y, r, 0xa4c4ff);
                for (u, v) in [(0.8, -0.76), (1.22, -0.3), (-1.1, 0.6)] {
                    disc(win, x + u * r, y + v * r, 2.4, 0xfef0b9);
                }
                disc(win, x - 0.45 * r, y - 0.25 * r, r * 0.19, 0x84a5e1);
                disc(win, x + 0.22 * r, y + 0.36 * r, r * 0.26, 0x84a5e1);
            } else {
                disc(win, x, y, r, 0xffcb45);
                for i in 0..8 {
                    let a = std::f32::consts::TAU * i as f32 / 8.;
                    let (u, v) = a.sin_cos();
                    line(
                        win,
                        x + u * r * 1.2,
                        y + v * r * 1.2,
                        x + u * r * 1.53,
                        y + v * r * 1.53,
                        3.4,
                        0xffcb45,
                    );
                }
            }
        }
        if self.cloud {
            let y = if self.precip == Precip::None {
                61.
            } else {
                54.
            };
            let ink = if self.precip == Precip::None {
                0xdce9fc
            } else {
                0x9eb9db
            };
            disc(win, 49., y - 12., 22., ink);
            rect(win, 12., y - 17., 76., 31., ink);
            disc(win, 70., y - 6., 17., ink);
        }
        if self.fog {
            for (x, y, w) in [
                (20., 27., 61.),
                (9., 40., 78.),
                (15., 53., 71.),
                (28., 66., 51.),
            ] {
                rect(win, x, y, w, 6., 0xb5cbe5);
            }
        }
        if self.precip != Precip::None {
            let n = if self.heavy { 5 } else { 3 };
            for i in 0..n {
                if self.thunder && i == n / 2 {
                    continue;
                }
                let x = 30. + 46. * i as f32 / (n - 1) as f32;
                if self.precip == Precip::Snow || (self.precip == Precip::Sleet && i % 2 == 0) {
                    for (u, v) in [(0., 5.), (4., -2.), (4., 2.)] {
                        line(win, x - u, 81. - v, x + u, 81. + v, 1.9, 0xe3f6ff);
                    }
                } else {
                    line(win, x, 73., x - 5., 87., 4., 0x45b8ff);
                }
            }
        }
        if self.thunder {
            for (a, b, x, y) in [
                (56., 56., 45., 73.),
                (43., 73., 57., 73.),
                (55., 73., 45., 92.),
            ] {
                line(win, a, b, x, y, 5., 0xffcb45);
            }
        }
    }
}

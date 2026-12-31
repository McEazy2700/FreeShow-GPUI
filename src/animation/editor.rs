use super::{KINDS, Marquee, PHASES, Phases};
use crate::{
    Cmd, Desk, V, col, json, row,
    transition::{DIRECTIONS, EASINGS, Take, Transition, cycle},
    ui::button,
};
use anyhow::{Result, ensure};
use gpui::{Context, Div, canvas, div, prelude::*, px, rgb};
use std::time::Instant;

const SCROLL: [&str; 5] = [
    "none",
    "right_left",
    "left_right",
    "bottom_top",
    "top_bottom",
];

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Toggle,
    Phase(usize),
    Kind,
    Ease,
    Duration(i32),
    Offset,
    Direction,
    Inherit,
    Play,
    Scroll,
    Speed(i16),
    Gap(i16),
}

pub struct Draft {
    open: bool,
    phase: usize,
    phases: Phases,
    edited: [bool; 3],
    reset: bool,
    scroll: Marquee,
    scroll_changed: bool,
    preview: Option<Instant>,
}
impl Draft {
    pub fn new(raw: &V) -> Self {
        Self {
            open: false,
            phase: 2,
            phases: Phases::read(&raw["actions"]["transition"]).unwrap_or(Phases {
                base: None,
                parts: [None; 3],
            }),
            edited: [false; 3],
            reset: false,
            scroll: Marquee::read(&raw["scrolling"]).unwrap_or_default(),
            scroll_changed: false,
            preview: None,
        }
    }
    pub fn changed(&self) -> bool {
        self.scroll_changed || self.reset || self.edited.contains(&true)
    }
    fn current(&self, global: Transition) -> Transition {
        self.phases
            .choose(self.phase != 1, self.phase == 2)
            .unwrap_or(global)
    }
    pub fn command(&mut self, cmd: Action, global: Transition) {
        use self::Action::*;
        match cmd {
            Toggle => {
                self.open = !self.open;
                self.preview = None;
                return;
            }
            Phase(i) => self.phase = i.min(2),
            Inherit => {
                self.phases = Phases {
                    base: None,
                    parts: [None; 3],
                };
                self.reset = true;
                self.edited = [false; 3];
            }
            Play => {}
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
                let mut t = self.current(global);
                match cmd {
                    Kind => {
                        t.kind = cycle(&KINDS, t.kind);
                        if t.kind == "spin" {
                            super::spin::warm();
                        }
                        if t.kind != "none" && t.duration == 0 {
                            t.duration = 500;
                        }
                    }
                    Ease => t.easing = cycle(&EASINGS, t.easing),
                    Direction => t.direction = cycle(&DIRECTIONS, t.direction),
                    Duration(n) => t.duration = t.duration.saturating_add_signed(n).min(60000),
                    Offset => {
                        t.offset = if t.offset >= 100 {
                            0
                        } else {
                            (t.offset + 10).min(100)
                        }
                    }
                    _ => unreachable!(),
                }
                self.edited[self.phase] = true;
                self.phases.parts[self.phase] = Some(t);
            }
        }
        self.preview = Some(Instant::now());
    }
    pub fn write(&self, item: &mut V) -> Result<()> {
        ensure!(item.is_object(), "Invalid item");
        if self.scroll_changed {
            ensure!(
                item["scrolling"].is_null() || item["scrolling"].is_object(),
                "Invalid scrolling settings"
            );
            item["scrolling"]["type"] = json!(self.scroll.direction);
            item["scrolling"]["speed"] = json!(self.scroll.seconds);
            item["scrolling"]["gap"] = json!(self.scroll.gap);
        }
        if self.reset && !self.edited.contains(&true) && item["actions"]["transition"].is_null() {
            return Ok(());
        }
        if self.reset || self.edited.contains(&true) {
            ensure!(
                item["actions"].is_null() || item["actions"].is_object(),
                "Invalid item actions"
            );
            let a = &mut item["actions"];
            if self.reset
                && let Some(map) = a.as_object_mut()
            {
                map.remove("transition");
            }
            ensure!(
                a["transition"].is_null() || a["transition"].is_object(),
                "Invalid item transition"
            );
            for (n, &phase) in PHASES.iter().enumerate() {
                if !self.edited[n] {
                    continue;
                }
                let Some(t) = self.phases.parts[n] else {
                    continue;
                };
                let part = &mut a["transition"][phase];
                if !part.is_object() {
                    *part = json!({});
                }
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
        }
        Ok(())
    }
}

impl Desk {
    pub fn animation_tools(&self, cx: &Context<Self>) -> Div {
        use self::Action::*;
        let e = &self.editor;
        let a = &e.animation;
        let t = a.current(e.transitions[0]);
        let btn = |label: &str, cmd| button(cx, "", label.to_owned(), Cmd::Animate(cmd)).px_1();
        let band = || row().flex_wrap().gap_1().flex_none();
        let mut view = col().gap_1().flex_none().child(
            btn(
                if a.open {
                    "▾  Item animation"
                } else {
                    "▸  Item animation"
                },
                Toggle,
            )
            .justify_start()
            .bg(crate::theme::chrome(0x33394a)),
        );
        if !a.open {
            return view;
        }
        view = view
            .child(
                band().children(["In", "Out", "Between"].into_iter().enumerate().map(
                    |(i, name)| {
                        btn(name, Phase(i))
                            .when(a.phase == i, |d| d.bg(crate::theme::chrome(0xb51c69)))
                    },
                )),
            )
            .child(
                band()
                    .child(btn(t.kind, Kind).bg(crate::theme::chrome(0x363d51)))
                    .child(btn(t.easing, Ease))
                    .child(btn("Inherit", Inherit)),
            )
            .when(t.kind != "none", |d| {
                d.child(
                    band()
                        .child(btn("−", Duration(-100)))
                        .child(format!("{} ms", t.duration))
                        .child(btn("+", Duration(100)))
                        .child(btn(&format!("Lag {}%", t.offset), Offset)),
                )
            })
            .when(matches!(t.kind, "slide" | "fly"), |d| {
                d.child(btn(&t.direction.replace('_', " → "), Direction))
            })
            .child(
                band().child("Scroll").child(
                    btn(&a.scroll.direction.replace('_', " → "), Scroll)
                        .bg(crate::theme::chrome(0x363d51)),
                ),
            )
            .when(a.scroll.direction != "none", |d| {
                d.child(
                    band()
                        .child("Speed")
                        .child(btn("−", Speed(-1)))
                        .child(format!("{} s", a.scroll.seconds))
                        .child(btn("+", Speed(1))),
                )
                .child(
                    band()
                        .child("Gap")
                        .child(btn("−", Gap(-10)))
                        .child(format!("{} px", a.scroll.gap))
                        .child(btn("+", Gap(10))),
                )
            })
            .child(btn("Preview animation", Play));
        if let Some(start) = a.preview {
            let mut cue = e.cue.clone();
            let mut l = e.style.clone();
            let body = e.lyric_body(cx).0;
            if body != l.text {
                l.text = body;
                l.rich = crate::rich::Rich::plain(&l);
            }
            l.scrolling = (a.scroll.direction != "none").then_some(a.scroll);
            l.timing = None;
            cue.layers = std::sync::Arc::new(vec![l]);
            let change = Take {
                start,
                between: a.phase == 2,
                item_end: 0,
                prior_ms: u32::MAX,
                text: t,
                media: t,
            };
            let ms = change.elapsed();
            let frame = crate::screen::items(
                &cue,
                176.,
                Default::default(),
                false,
                false,
                &self.fonts,
                Some((change, ms, a.phase != 1)),
                Some(start),
            );
            view = view.child(
                div()
                    .relative()
                    .overflow_hidden()
                    .w(px(176.))
                    .h(px(99.))
                    .bg(rgb(0))
                    .child(frame)
                    .when(ms < t.total(), |d| {
                        d.child(
                            canvas(|_, _, _| {}, |_, _, win, _| win.request_animation_frame())
                                .absolute()
                                .size_full(),
                        )
                    }),
            );
        }
        view
    }
}

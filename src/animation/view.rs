use super::{
    Action, KINDS,
    editor::{BASE, Settings, direction},
};
use crate::{
    Cmd, Desk, Layer, V, col,
    locale::tr,
    row, theme,
    timing::Timing,
    transition::{Take, Transition},
    ui::button,
    value,
};
use gpui::{Context, Div, canvas, div, prelude::*, px, rgb};
use std::{sync::Arc, time::Instant};

const PREVIEW_LAYERS: usize = 24;
const MAX_PREVIEW_WAIT: u32 = 5000;
const MAX_PREVIEW_DISPLAY: u32 = 10000;

pub(super) fn preview_timing(
    settings: Settings,
    phase: usize,
    global: Transition,
    delays: [u32; 2],
) -> Timing {
    // A base preview isolates the default so an authored entrance override
    // cannot mask the property being edited.
    Timing {
        delays: delays.map(|ms| ms.min(MAX_PREVIEW_WAIT)),
        display_ms: settings.display_ms.min(MAX_PREVIEW_DISPLAY),
        custom: Some(super::Phases {
            base: Some(settings.current(phase, global)),
            ..Default::default()
        }),
    }
}

impl Desk {
    pub fn animation_tools(&self, cx: &Context<Self>) -> Div {
        use self::Action::*;
        let e = &self.editor;
        let a = &e.animation;
        let btn = |label: &str, cmd| button(cx, "", label.to_owned(), Cmd::Animate(cmd)).px_1();
        let selected = |label: &str, cmd, active: bool| {
            btn(label, cmd).when(active, |v| {
                v.bg(theme::chrome(0xb51c69))
                    .text_color(theme::accent_text())
            })
        };
        let band = || row().flex_wrap().gap_1().flex_none();
        let mut view = col().gap_1().flex_none().child(
            btn(
                &format!(
                    "{}  {}",
                    if a.open { "▾" } else { "▸" },
                    tr("Item animation")
                ),
                Toggle,
            )
            .justify_start()
            .bg(theme::chrome(0x33394a)),
        );
        if !a.open {
            return view;
        }
        let ids = &e.position.ids;
        let primary = e.style.item;
        let id = ids.first().copied().unwrap_or(primary);
        let items = &self.show().data["slides"][&e.cue.id]["items"];
        let settings = |i: usize| a.settings(primary, i, &items[i]);
        let first = settings(id);
        let global = e.transitions[0];
        let t = first.current(a.phase, global);
        let group = ids.len() > 1;
        let has_override = |s: Settings| {
            if a.phase == BASE {
                s.phases.base.is_some()
            } else {
                s.phases.parts[a.phase].is_some()
            }
        };
        let mixed = ids.iter().skip(1).any(|&i| {
            let s = settings(i);
            s.current(a.phase, global) != t || has_override(s) != has_override(first)
        });
        let title = if group {
            let details = if mixed { " · mixed" } else { "" };
            format!("{} layers{details}", ids.len())
        } else {
            format!("{} {}", tr("Layer"), id + 1)
        };
        let label = |s: &str| div().text_size(px(12.)).child(s.to_string());
        view = view
            .child(label(&title))
            .child(
                band().children(
                    [
                        (tr("Base"), BASE),
                        (tr("In"), 0),
                        (tr("Out"), 1),
                        (tr("Between"), 2),
                    ]
                    .map(|(name, i)| selected(name.as_ref(), Phase(i), a.phase == i)),
                ),
            )
            .child(
                band().children(
                    KINDS
                        .into_iter()
                        .zip([
                            tr("None"),
                            tr("Fade"),
                            tr("Crossfade"),
                            crate::locale::slide_motion(),
                            tr("Scale"),
                            tr("Blur"),
                            tr("Spin"),
                            tr("Fly"),
                        ])
                        .map(|(kind, name)| {
                            selected(name.as_ref(), Kind(kind), !mixed && kind == t.kind)
                        }),
                ),
            );
        if mixed {
            view = view.child(label(
                "Values show the first layer. Steps adjust each layer separately.",
            ));
        }
        if a.phase == BASE && first.phases.parts.iter().any(Option::is_some) {
            view = view.child(label("Specific phases override Base."));
        }
        if t.kind != "none" || mixed {
            view = view
                .child(
                    band()
                        .child(btn("−", Duration(-100)))
                        .child(format!("{} ms", t.duration))
                        .child(btn("+", Duration(100)))
                        .child(btn("+1 s", Duration(1000))),
                )
                .child(band().child(btn(t.easing, Ease)).when(a.phase != 1, |v| {
                    v.child(btn(&format!("Lag {}%", t.offset), Offset))
                }));
        }
        if matches!(t.kind, "slide" | "fly") {
            view = view.child(btn(
                &direction(t.direction, a.phase).replace('_', " → "),
                Direction,
            ));
        }
        if t.kind == "spin"
            && e.cue.layers.iter().any(|l| {
                (if ids.is_empty() {
                    l.item == primary
                } else {
                    ids.contains(&l.item)
                }) && (l.image.is_some()
                    || l.video.is_some()
                    || l.widget.is_some()
                    || l.camera.is_some())
            })
        {
            view = view.child(label("Media and widgets fade during Spin."));
        }
        view = view.child(
            band()
                .when(a.phase != BASE, |v| {
                    v.child(btn(tr("Reset phase").as_ref(), Follow))
                })
                .child(btn(tr("Inherit all").as_ref(), Inherit)),
        );
        if !ids.is_empty() && !ids.contains(&primary) {
            for (i, name) in [tr("In"), tr("Out")].into_iter().enumerate() {
                view = view.child(
                    band()
                        .child(name)
                        .child(btn("−", Wait(i, -100)))
                        .child(format!("{} s", first.delays[i] as f64 / 1000.))
                        .child(btn("+", Wait(i, 100)))
                        .child(btn("+1 s", Wait(i, 1000)))
                        .child(btn("0", Wait(i, i32::MIN))),
                );
            }
        }
        let display = if ids
            .iter()
            .skip(1)
            .any(|&i| settings(i).display_ms != first.display_ms)
        {
            tr("Mixed").to_string()
        } else if first.display_ms == 0 {
            tr("Until cleared").to_string()
        } else {
            format!("{} s", first.display_ms as f64 / 1000.)
        };
        view = view
            .child(label(tr("Display duration").as_ref()))
            .child(
                band()
                    .child(display)
                    .child(btn(tr("Reset").as_ref(), Display(i32::MIN))),
            )
            .child(
                band()
                    .child(btn("−1 s", Display(-1000)))
                    .child(btn("−0.1", Display(-100)))
                    .child(btn("+0.1", Display(100)))
                    .child(btn("+1 s", Display(1000))),
            );
        if ids.is_empty() && e.table.is_none() {
            let scroll = first.scroll;
            view = view.child(band().child(tr("Scroll")).child(
                btn(&scroll.direction.replace('_', " → "), Scroll).bg(theme::chrome(0x363d51)),
            ));
            if scroll.direction != "none" {
                view = view
                    .child(
                        band()
                            .child(tr("Speed"))
                            .child(btn("−", Speed(-1)))
                            .child(format!("{} s", scroll.seconds))
                            .child(btn("+", Speed(1))),
                    )
                    .child(
                        band()
                            .child(tr("Gap"))
                            .child(btn("−", Gap(-10)))
                            .child(format!("{} px", scroll.gap))
                            .child(btn("+", Gap(10))),
                    );
            }
        }
        view = view.child(
            band()
                .child(btn(tr("Preview animation").as_ref(), Play))
                .when(a.preview.is_some(), |v| {
                    v.child(btn(tr("Stop").as_ref(), Stop))
                }),
        );
        if let Some(start) = a.preview {
            if ids.len() > PREVIEW_LAYERS {
                return view.child(label("Select up to 24 layers to preview together."));
            }
            view = view.child(self.preview_animation(items, start, cx));
        }
        view
    }
    fn preview_animation(&self, items: &V, start: Instant, cx: &Context<Self>) -> Div {
        let e = &self.editor;
        let a = &e.animation;
        let global = e.transitions[0];
        let mut cue = e.cue.clone();
        let mut layers: Vec<Layer> = if e.position.active() {
            e.cue
                .layers
                .iter()
                .filter(|l| e.position.ids.contains(&l.item))
                .cloned()
                .collect()
        } else {
            vec![e.style.clone()]
        };
        let enter = a.phase != 1;
        let mut end = 0;
        let mut timed_preview = false;
        let ms = start.elapsed().as_millis().min(u32::MAX as u128) as u32;
        let mut shortened = false;
        for l in &mut layers {
            let s = a.settings(e.style.item, l.item, &items[l.item]);
            let mut delays = s.delays;
            if l.item == e.style.item {
                *l = e.style.clone();
                if e.table.is_none() {
                    let body = e.lyric_body(cx).0;
                    if l.text != body {
                        l.text = body;
                        l.rich = crate::rich::Rich::plain(l);
                    }
                }
                for (i, field) in e.item_delays.iter().enumerate() {
                    if let Ok(seconds) = value(field, cx).trim().parse::<f64>()
                        && (0.0..=86400.).contains(&seconds)
                    {
                        delays[i] = (seconds * 1000.).round() as u32;
                    }
                }
            }
            shortened |= delays[usize::from(!enter)] > MAX_PREVIEW_WAIT;
            let timing = preview_timing(s, a.phase, global, delays);
            if enter && timing.display_ms > 0 {
                timed_preview |= s.display_ms > MAX_PREVIEW_DISPLAY;
                end = end.max(timing.display_ms);
            } else {
                end = end.max(timing.end(global, enter, a.phase == 2));
            }
            l.timing = Some(Arc::new(timing));
            l.scrolling = (s.scroll.direction != "none").then_some(s.scroll);
        }
        if enter {
            layers.retain(|l| {
                l.timing
                    .as_ref()
                    .is_none_or(|t| t.display_ms == 0 || t.display_ms > ms)
            });
        }
        e.position.preview(&mut layers);
        cue.layers = Arc::new(layers);
        let change = Take {
            start,
            between: a.phase == 2,
            item_end: end,
            prior_ms: u32::MAX,
            text: global,
            media: global,
        };

        let frame = crate::screen::items(
            &cue,
            176.,
            Default::default(),
            false,
            false,
            &self.fonts,
            Some((change, ms, enter)),
            Some(start),
        );
        col()
            .gap_1()
            .child(
                div()
                    .relative()
                    .overflow_hidden()
                    .w(px(176.))
                    .h(px(99.))
                    .bg(rgb(0))
                    .child(frame)
                    .when(ms < end, |v| {
                        v.child(
                            canvas(|_, _, _| {}, |_, _, win, _| win.request_animation_frame())
                                .absolute()
                                .size_full(),
                        )
                    }),
            )
            .when(timed_preview, |v| {
                v.child(
                    div()
                        .text_size(px(12.))
                        .child("Preview limits display to 10 s."),
                )
            })
            .when(shortened, |v| {
                v.child(
                    div()
                        .text_size(px(12.))
                        .child("Preview limits waits to 5 s."),
                )
            })
    }
}

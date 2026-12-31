use super::{Action as Op, CLOCK, metadata};
use crate::{Cmd, Desk, col, row, theme::chrome, ui::button, widget::Widget};
use gpui::{prelude::*, *};
use gpui_component::input::Input;
use std::time::Instant;

// Subscribe only views that actually paint the beat strip. An idle
// metronome doesn't request any frames. Use the existing presentation tick.
#[derive(Default)]
struct Viewers(Vec<EntityId>);
impl Global for Viewers {}
const LABELS: [&str; 16] = [
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];
pub(crate) fn render(view: Div, ink: u32) -> Div {
    view.overflow_hidden().child(
        canvas(
            |_, _, _| (),
            move |bounds, _, win, cx| {
                let width = f32::from(bounds.size.width);
                let height = f32::from(bounds.size.height);
                if width < 2. || height < 2. || !width.is_finite() || !height.is_finite() {
                    return;
                }
                let beat = CLOCK.with_borrow(|clock| clock.at(Instant::now()));
                if CLOCK.with_borrow(|c| c.start.is_some()) {
                    let id = win.current_view();
                    let v = &mut cx.default_global::<Viewers>().0;
                    if v.len() < 64 && !v.contains(&id) {
                        v.push(id);
                    }
                }
                let origin = bounds.origin;
                let rect = |x: f32, y: f32, w: f32, h: f32| {
                    Bounds::new(origin + point(px(x), px(y)), size(px(w), px(h)))
                };
                let step = width / f32::from(beat.count);
                let gap = (step * 0.07).min(height * 0.05);
                let h = (height * 0.68).min(width * 0.25);
                let y = (height - h * 1.42) * 0.5;
                let r = (h * 0.08).min(step * 0.1);
                let points = (h * 0.66).min(step * 0.52).min(180.);
                let mut face = font(".SystemUIFont");
                face.weight = FontWeight::BOLD;
                for (i, &text) in LABELS.iter().take(beat.count as usize).enumerate() {
                    let active = i + 1 == beat.number as usize;
                    let x = i as f32 * step;
                    let color = if !active {
                        0x343949
                    } else if i == 0 {
                        0xd80075
                    } else {
                        0x6169ce
                    };
                    let area = rect(x + gap * 0.5, y, step - gap, h);
                    win.paint_quad(fill(area, rgb(color)).corner_radii(px(r)));
                    if points < 4. {
                        continue;
                    }
                    let run = TextRun {
                        len: text.len(),
                        font: face.clone(),
                        color: rgb(ink).into(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let line = win.text_system().shape_line(
                        SharedString::new_static(text),
                        px(points),
                        &[run],
                        None,
                    );
                    let lh = line.ascent + line.descent;
                    let pos = area.center() - point(line.width * 0.5, lh * 0.5);
                    let _ = line.paint(pos, lh, win, cx);
                }
                let mid = y + h * 1.24;
                let strip = h * 0.19;
                let dot = if beat.number == 1 { h * 0.31 } else { strip };
                win.paint_quad(
                    fill(rect(0., mid - strip * 0.5, width, strip), rgb(0x191923))
                        .corner_radii(px(strip * 0.5)),
                );
                let dot_color = if beat.number == 1 { 0xff4bb4 } else { ink };
                win.paint_quad(
                    fill(
                        rect((width - dot) * beat.position, mid - dot * 0.5, dot, dot),
                        rgb(dot_color),
                    )
                    .corner_radii(px(dot * 0.5)),
                );
            },
        )
        .absolute()
        .size_full(),
    )
}
fn op(cx: &Context<Desk>, label: impl crate::locale::ButtonLabel, a: Op) -> Stateful<Div> {
    button(cx, "", label, Cmd::Metro(a))
}
impl Desk {
    pub(crate) fn metronome_motion(&self, cx: &mut App) -> bool {
        if cx.try_global::<Viewers>().is_none() {
            return false;
        }
        let views = std::mem::take(&mut cx.global_mut::<Viewers>().0);
        let active = !views.is_empty() && self.metronome.clock.start.is_some();
        for entity in views {
            cx.notify(entity);
        }
        active
    }
    pub(crate) fn metronome_badge(&self, head: Div, cx: &Context<Desk>) -> Div {
        if self.metronome.clock.start.is_none() {
            return head;
        }
        let audio = self.metronome.stream.is_some();
        let mode = if audio { "Clicks" } else { "BPM" };
        head.child(
            button(
                cx,
                "stop",
                format!("{mode} {} · Stop", self.metronome.clock.settings.tempo),
                Cmd::Metro(Op::Stop),
            )
            .bg(chrome(if audio { 0x752737 } else { 0x343949 }))
            .h_full(),
        )
    }
    pub(crate) fn metronome_controls(
        &self,
        controls: Div,
        body: Stateful<Div>,
        cx: &Context<Desk>,
    ) -> (Div, Stateful<Div>) {
        use Op::*;
        let p = &self.metronome;
        let s = p.clock.settings;
        let controls = controls
            .child(button(cx, "audio", "Audio files", Cmd::Drawer("Audio")))
            .child(if p.clock.start.is_some() {
                button(cx, "stop", "Stop", Cmd::Metro(Stop))
            } else {
                button(cx, "play", "Start visual", Cmd::Metro(Start))
            })
            .child(op(cx, "−10", Tempo(-10)))
            .child(op(cx, "−", Tempo(-1)))
            .child(format!("{} BPM", s.tempo))
            .child(op(cx, "+", Tempo(1)))
            .child(op(cx, "+10", Tempo(10)))
            .child(div().w(px(76.)).flex_none().child(Input::new(&p.tempo)))
            .child(op(cx, "Set", Set))
            .child(op(cx, "Tap", Tap))
            .child(op(cx, "−", Beats(-1)))
            .child(format!("{} beats", s.beats))
            .child(op(cx, "+", Beats(1)))
            .when_some(metadata(self.show()), |v, bpm| {
                v.child(op(cx, format!("Use show BPM ({bpm})"), Metadata))
            });
        let preview = render(
            div().relative().flex_1().min_w(px(225.)).h(px(60.)),
            0xffffff,
        );
        let clicks = if p.stream.is_some() {
            op(cx, "Mute clicks", Mute).bg(chrome(0x752737))
        } else {
            op(cx, "Play clicks on default device", Clicks).bg(chrome(0x493047))
        };
        let primary = row()
            .w_full()
            .gap_3()
            .flex_none()
            .child(preview)
            .child(clicks)
            .child(op(cx, if s.wood { "Wood" } else { "Metal" }, Wood))
            .child(op(cx, "Save defaults", Save));
        let level = |name: &str, high: bool, n: u16| {
            row()
                .gap_1()
                .child(op(cx, "−", Volume(high, -25)))
                .child(format!("{name} {n}%"))
                .child(op(cx, "+", Volume(high, 25)))
        };
        let linked = self.show().options(self.cue())["actions"]["slideActions"]
            .as_array()
            .is_some_and(|rows| rows.iter().take(128).any(super::dedicated));
        let options = row()
            .gap_3()
            .flex_none()
            .flex_wrap()
            .child(level("Downbeat", true, s.accent))
            .child(level("Other beats", false, s.secondary))
            .child(button(
                cx,
                "",
                if linked {
                    "Update slide tempo"
                } else {
                    "Start visual on this slide"
                },
                Cmd::MetroCue(Some(false)),
            ))
            .child(button(
                cx,
                "",
                "Use show BPM on slide",
                Cmd::MetroCue(Some(true)),
            ))
            .when(linked, |v| {
                v.child(button(cx, "", "Unlink", Cmd::MetroCue(None)))
            });
        (controls,body.child(primary).child(options).child("Slide actions start silent visuals. Use Edit to add a visible metronome item. Clicks use the system default audio device."))
    }
    pub(crate) fn metronome_tools(&self, cx: &Context<Desk>) -> Div {
        let mut tools =
            col()
                .gap_1()
                .child(button(cx, "add", "Metronome", Cmd::Widget("metronome")));
        for layer in self
            .cue()
            .layers
            .iter()
            .filter(|l| matches!(l.widget.as_deref(), Some(Widget::Metronome)))
        {
            tools = tools.child(button(
                cx,
                "delete",
                "Remove metronome",
                Cmd::RemoveWidget(layer.item),
            ));
        }
        tools
    }
}

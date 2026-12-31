use super::{Face, Indicator, Layer};
use gpui::{
    Div, FontWeight, PathBuilder, TextAlign, canvas, div, point, prelude::*, px, rgb, rgba,
};
use std::f32::consts::TAU;

fn estimate(text: &str, w: f32) -> f32 {
    let units = text
        .chars()
        .map(|c| if c.is_ascii() { 0.62 } else { 1. })
        .sum::<f32>();
    w / units.max(1.)
}
impl Indicator {
    pub(crate) fn render(&self, l: &Layer, view: Div, width: f32) -> Div {
        let scale = width / 1920.;
        let w = l.bounds[2] * scale;
        let h = l.bounds[3] * scale;
        if w < 1. || h < 1. {
            return view;
        }
        let fg = rgb(l.fg);
        let size = (l.size * scale).min(h * 0.8);
        let view = view
            .text_color(fg)
            .overflow_hidden()
            .when(l.bold, |v| v.font_weight(FontWeight::BOLD));
        match &self.face {
            Face::Text(override_color) => {
                let n = size.min(estimate(&self.caption, w)).max(0.5);
                let align = match l.align.as_str() {
                    "left" => TextAlign::Left,
                    "right" => TextAlign::Right,
                    _ => TextAlign::Center,
                };
                let layout = match l.vertical.as_str() {
                    "flex-start" => view.justify_start(),
                    "flex-end" => view.justify_end(),
                    _ => view.justify_center(),
                };
                let mut line = div()
                    .w_full()
                    .text_align(align)
                    .whitespace_nowrap()
                    .text_size(px(n))
                    .line_height(px(n * 1.16));
                if self.kind == "slide_tracker"
                    && let Some((here, total)) = self.caption.split_once('/')
                {
                    line = line
                        .child(
                            div()
                                .text_color(rgb(override_color.unwrap_or(l.fg)))
                                .child(here.to_owned()),
                        )
                        .child(format!("/{total}"));
                    // Keep the number and total on a single baseline.
                    return layout.child(
                        line.flex()
                            .flex_row()
                            .when(align == TextAlign::Center, |v| v.justify_center())
                            .when(align == TextAlign::Right, |v| v.justify_end()),
                    );
                }
                layout.child(
                    line.text_color(rgb(override_color.unwrap_or(l.fg)))
                        .child(self.caption.clone()),
                )
            }
            Face::Bar(progress, accent) => view
                .when(accent.is_some(), |v| v.bg(rgba(0xffffff30)))
                .child(
                    div()
                        .h_full()
                        .w(px(w * progress))
                        .bg(rgb(accent.unwrap_or(l.fg))),
                ),
            Face::Circle(progress, mask) => {
                let angle = TAU * progress;
                let ring = *mask;
                if angle <= 0. {
                    return view;
                }
                view.child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, _, win, _| {
                            let center = bounds.center();
                            let radius = f32::from(bounds.size.width.min(bounds.size.height)) * 0.5;
                            let thickness = (22. * scale).min(radius * 0.9).max(0.5);
                            let r = if ring {
                                radius - thickness * 0.5
                            } else {
                                radius
                            };
                            let mut path = if ring {
                                PathBuilder::stroke(px(thickness))
                            } else {
                                PathBuilder::fill()
                            };
                            let segments = (angle * 24.).ceil().max(2.) as usize;
                            let at = |i: usize| {
                                let (s, c) = (angle * i as f32 / segments as f32).sin_cos();
                                center + point(px(r * s), px(-r * c))
                            };
                            if ring {
                                path.move_to(at(0));
                            } else {
                                path.move_to(center);
                                path.line_to(at(0));
                            }
                            for i in 1..=segments {
                                path.line_to(at(i));
                            }
                            if !ring {
                                path.close();
                            }
                            if let Ok(path) = path.build() {
                                win.paint_path(path, fg);
                            }
                        },
                    )
                    .size_full(),
                )
            }
            Face::Agenda(rows) => {
                if rows.is_empty() {
                    return view;
                }
                let lines = rows.len() + rows.iter().filter(|r| !r.notes.is_empty()).count();
                let n = rows
                    .iter()
                    .fold(size.min(h / (lines as f32 * 1.3)), |n, r| {
                        n.min(estimate(&r.summary(), w))
                    })
                    .max(0.5);
                view.children(rows.iter().map(|r| {
                    let title = crate::row()
                        .w_full()
                        .gap(px(n * 0.35))
                        .whitespace_nowrap()
                        .text_size(px(n))
                        .line_height(px(n * 1.22))
                        .when(!r.time.is_empty(), |v| {
                            v.child(
                                div()
                                    .font_weight(FontWeight::BOLD)
                                    .text_size(px(n * 0.8))
                                    .child(r.time.clone()),
                            )
                        })
                        .child(r.name.clone())
                        .when(!r.location.is_empty(), |v| {
                            v.child(
                                div()
                                    .italic()
                                    .text_size(px(n * 0.9))
                                    .child(format!("– {}", r.location)),
                            )
                        });
                    crate::col()
                        .w_full()
                        .flex_none()
                        .child(title)
                        .when(!r.notes.is_empty(), |v| {
                            v.child(
                                div()
                                    .text_size(px(n * 0.8))
                                    .line_height(px(n))
                                    .pl(px(n * 1.5))
                                    .child(r.notes.replace(['\n', '\r'], " ")),
                            )
                        })
                }))
            }
            Face::Strip(rows, accent) => {
                let vertical = h > w;
                let cap = if vertical {
                    h / (size * 1.3)
                } else {
                    w / (size * 2.2)
                };
                let count = (cap as usize).clamp(1, rows.len().max(1));
                let selected = rows.iter().position(|(_, active)| *active).unwrap_or(0);
                let start = selected
                    .saturating_sub(count / 2)
                    .min(rows.len().saturating_sub(count));
                let box_w = if vertical { w } else { w / count as f32 };
                let container = if vertical { crate::col() } else { crate::row() };
                view.child(container.size_full().justify_center().children(
                    rows.iter().skip(start).take(count).map(|(text, active)| {
                        let n = size.min(estimate(text, box_w * 0.93)).max(0.5);
                        div()
                            .flex_1()
                            .text_center()
                            .text_size(px(n))
                            .line_height(px(n * 1.16))
                            .when(*active, |v| {
                                v.text_color(rgb(*accent)).font_weight(FontWeight::BOLD)
                            })
                            .child(text.clone())
                    }),
                ))
            }
        }
    }
}

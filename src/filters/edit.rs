use super::{Channel, Op, operations};
use crate::{Cmd::Filter, Cue, Desk, Show, col, json, row, string, ui::button};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Div, div, prelude::*, px};

#[derive(Clone, Copy, Debug)]
pub(crate) enum Change {
    Step(Channel, i8),
    Reset,
}
impl Channel {
    fn title(self) -> &'static str {
        use Channel::*;
        match self {
            Brightness => "Brightness",
            Contrast => "Contrast",
            Saturation => "Saturation",
            Hue => "Hue",
            Blur => "Blur",
            Invert => "Invert",
            Grayscale => "Grayscale",
            Sepia => "Sepia",
            Opacity => "Opacity",
        }
    }
    fn display(self, n: f32) -> String {
        if self == Self::Hue {
            format!("{n:.0}°")
        } else if self == Self::Blur {
            format!("{n:.0}px")
        } else {
            format!("{:.0}%", n * 100.)
        }
    }
    fn step(self, n: f32, delta: i8) -> f32 {
        if self == Self::Hue {
            (n + delta as f32 * 15.).rem_euclid(360.)
        } else if self == Self::Blur {
            (n + delta as f32 * 2.).clamp(0., self.limit())
        } else {
            (n + delta as f32 * 0.1).clamp(0., self.limit())
        }
    }
}
fn css(ops: &[Op]) -> String {
    ops.iter()
        .map(|op| {
            format!(
                "{}({}{})",
                op.0.name(),
                op.value(),
                match op.0 {
                    Channel::Hue => "deg",
                    Channel::Blur => "px",
                    _ => "",
                }
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}
pub(crate) fn adjust(show: &mut Show, cue: &Cue, change: Change) -> Result<()> {
    let mut opts = show.options(cue).clone();
    if opts.is_null() {
        opts = json!({})
    }
    ensure!(opts.is_object(), "Unknown slide properties");
    match change {
        Change::Reset => {
            opts.as_object_mut().unwrap().remove("filter");
        }
        Change::Step(ch, delta) => {
            ensure!(
                opts["filter"].is_string() || opts["filter"].is_null(),
                "Reset the custom filter before editing"
            );
            let mut ops = operations(string(&opts["filter"]))
                .context("Reset the custom filter before editing")?;
            if let Some(pos) = ops.iter().rposition(|op| op.0 == ch) {
                let updated = Op::new(ch, ch.step(ops[pos].value(), delta));
                if updated.value() == ch.base() {
                    ops.remove(pos);
                } else {
                    ops[pos] = updated;
                }
            } else {
                ensure!(ops.len() < super::MAX_OPS, "Too many adjustments");
                let op = Op::new(ch, ch.step(ch.base(), delta));
                if op.value() != ch.base() {
                    ops.push(op)
                }
            }
            if ops.is_empty() {
                opts.as_object_mut().unwrap().remove("filter");
            } else {
                opts["filter"] = json!(css(&ops));
            }
        }
    }
    let entry = &mut show.order()[cue.index];
    if cue.child {
        ensure!(
            entry["children"].is_null() || entry["children"].is_object(),
            "Unknown child layout"
        );
        entry["children"][&cue.id] = opts;
    } else {
        *entry = opts;
    }
    Ok(())
}

impl Desk {
    pub(crate) fn filter_controls(&self, cx: &Context<Self>) -> Div {
        let options = self.show().options(self.cue());
        let mut panel = col().gap_1().flex_none().child(
            row()
                .justify_between()
                .child("Background color")
                .child(button(cx, "", "Reset", Filter(Change::Reset)).px_1()),
        );
        let Some(ops) = operations(string(&options["filter"]))
            .filter(|_| options["filter"].is_null() || options["filter"].is_string())
        else {
            return panel.child(
                div()
                    .text_size(px(11.))
                    .child("Unsupported filter kept in file. Reset to replace it."),
            );
        };
        panel = panel.child(
            div()
                .text_size(px(11.))
                .child("Applies to this slide occurrence only."),
        );
        for ch in Channel::ALL {
            let n = ops
                .iter()
                .rev()
                .find(|op| op.0 == ch)
                .map(|op| op.value())
                .unwrap_or_else(|| ch.base());
            panel = panel.child(
                row()
                    .justify_between()
                    .child(div().text_size(px(12.)).child(ch.title()))
                    .child(
                        row()
                            .child(button(cx, "remove", "", Filter(Change::Step(ch, -1))).px_1())
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .w(px(42.))
                                    .text_center()
                                    .child(ch.display(n)),
                            )
                            .child(button(cx, "add", "", Filter(Change::Step(ch, 1))).px_1()),
                    ),
            );
        }
        panel
    }
}

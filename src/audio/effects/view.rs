use super::super::{
    Button, model,
    panel::{button, line, note},
};
use super::{
    Action::*,
    Desk,
    Knob::{self, *},
    Panel, dsp,
};
use crate::{col, row};
use gpui::{Context, Div, div, prelude::*, px, rgb};
use std::sync::atomic::Ordering;

impl Panel {
    pub(in crate::audio) fn controls(
        &self,
        cue: &model::Cue,
        path: &std::path::Path,
        cx: &Context<Desk>,
    ) -> Div {
        let s = self.settings;
        let btn = |label, cmd| button(cx, label, Button::Fx(cmd));
        let toggle = |label, cmd, on| {
            btn(label, cmd).when(on, |v| {
                v.bg(crate::theme::chrome(0xb90972))
                    .text_color(crate::theme::accent_text())
            })
        };
        let knob = |label: String, k: Knob, step: i16, unit: &str| {
            let (n, _, _) = k.read(s);
            col()
                .gap_1()
                .flex_none()
                .w(px(116.))
                .child(note(label))
                .child(
                    row()
                        .justify_between()
                        .gap_1()
                        .child(btn("−", Adjust(k, -step)))
                        .child(format!("{n}{unit}"))
                        .child(btn("+", Adjust(k, step))),
                )
        };
        let mut page = col()
            .flex_none()
            .p_2()
            .gap_2()
            .bg(crate::theme::chrome(0x191d29))
            .child(
                row()
                    .gap_2()
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(format!("Audio effects  •  {}", model::filename(path))),
                    )
                    .child(btn("Close", Close)),
            );
        if let Some(active) = &cue.effects {
            page = page.child(
                line()
                    .child(if active.bypass {
                        "Original track"
                    } else {
                        "Processed track"
                    })
                    .child(btn(
                        if active.bypass {
                            "Use processed"
                        } else {
                            "Bypass effects"
                        },
                        Bypass,
                    )),
            );
        }
        page = page
            .child(note("Gain and equalizer • dB"))
            .child(
                line().child(knob("Input".into(), Gain, 1, "")).children(
                    dsp::HZ
                        .iter()
                        .enumerate()
                        .map(|(i, hz)| knob(format!("{hz} Hz"), Band(i), 1, "")),
                ),
            )
            .child(
                line()
                    .child(toggle("Compressor", Compressor, s.compressor))
                    .child(toggle("Peak limiter", Limiter, s.limiter))
                    .child(btn("Reset controls", Reset)),
            )
            .when(s.compressor, |ui| {
                ui.child(
                    line()
                        .child(knob("Threshold".into(), Threshold, 1, " dB"))
                        .child(knob("Knee".into(), Knee, 1, " dB"))
                        .child(knob("Ratio".into(), Ratio, 1, "∶1"))
                        .child(knob("Attack".into(), Attack, 1, " ms"))
                        .child(knob("Release".into(), Release, 10, " ms")),
                )
            })
            .when(s.limiter, |ui| {
                ui.child(
                    line()
                        .child(knob("Ceiling".into(), Ceiling, 1, " dB"))
                        .child(knob("Release".into(), Recovery, 5, " ms")),
                )
            });
        page = page.child(note(
            "Creates a private WAV copy. The source stays unchanged. No sound starts automatically.",
        ));
        // Preserve the controls' positions during processing. Collapsing
        // them can scroll a Play button under the operator's pointer.
        if let Some(work) = &self.work {
            return page.child(
                line()
                    .child(format!(
                        "Processing {} s",
                        model::seconds(work.millis.load(Ordering::Relaxed))
                    ))
                    .child(btn("Cancel", Cancel)),
            );
        }
        if let Some(result) = &self.ready {
            let stats = &result.stats;
            page = page
                .child(note(format!(
                    "{} s • {} Hz • {} ch • 16-bit PCM",
                    model::seconds(result.millis),
                    result.rate,
                    result.channels
                )))
                .child(note(format!(
                    "Peak {:.1} → {:.1} dBFS • Maximum reduction {:.1} dB",
                    dsp::db(stats.input),
                    dsp::db(stats.output),
                    -dsp::db(1. - stats.reduction)
                )));
            if stats.clipped > 0 {
                page = page.child(div().text_color(rgb(0xff9966)).child(format!(
                    "{} clipped samples. Lower gain or enable the peak limiter and render again.",
                    stats.clipped
                )));
            } else {
                page = page.child(
                    line()
                        .child(btn("Apply to cue", Apply))
                        .child(note("Takes effect on the next playlist start.")),
                );
            }
        } else {
            page = page.child(
                line()
                    .child(btn("Render copy", Render))
                    .child(note("Local mono or stereo • 192 MiB input limit")),
            );
        }
        if !self.message.is_empty() {
            page = page.child(note(self.message.clone()));
        }
        page
    }
}

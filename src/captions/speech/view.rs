use super::{Action, Console, Desk, Mode};
use crate::captions::view::{Action::Speech, button, line, preview};
use gpui::{Context, Div, ParentElement, Stateful, Styled, div, prelude::FluentBuilder};

impl Console {
    pub(in crate::captions) fn render(
        &self,
        mut body: Stateful<Div>,
        api: bool,
        cx: &Context<Desk>,
    ) -> Stateful<Div> {
        use self::Action::*;
        let btn = |action, label| button(cx, Speech(action), label);
        body = body.child(line().child("Offline speech · Windows desktop").child(btn(
            Close,
            if self.active() {
                "Stop & return"
            } else {
                "Back to captions"
            },
        )));
        if self.scan.is_some() {
            return body.child("Looking for local speech languages and microphone names…");
        }
        if !self.active() && self.review.is_none() {
            body = body.child(
                line()
                    .child(btn(Scan, "Scan devices"))
                    .child("Lists speech languages and inputs. The microphone stays off."),
            );
        }
        let Some(d) = &self.devices else {
            return body;
        };
        let edit = !self.active() && self.review.is_none();
        if let Some(e) = d.engines.get(self.engine) {
            body = body.child(
                line()
                    .child(format!("Language · {}", e.label()))
                    .when(edit && d.engines.len() > 1, |row| {
                        row.child(btn(Engine, "Next language"))
                    }),
            );
        }
        if let Some(m) = d.inputs.get(self.input) {
            body = body.child(
                line()
                    .child(format!("Microphone · {}", m.label()))
                    .when(edit && d.inputs.len() > 1, |row| {
                        row.child(btn(Input, "Next microphone"))
                    }),
            );
        }
        if self.selected().is_err() {
            return body;
        }
        body=body.child("This microphone stays open only in Captions. Lock, Clear all or leave this page to stop. FreeShow sends no audio to a speech service and saves no transcript.");
        if self.stopping() {
            return body.child("Stopping microphone…");
        }
        if self.active() {
            body = body.child(line().child(btn(Stop, "Stop speech microphone")).child(
                if !self.listening {
                    "Starting microphone…"
                } else if self.live {
                    "LIVE · Speech goes to every visible captions item."
                } else {
                    "Listening · Private preview only."
                },
            ));
            if !self.live {
                body = body
                    .child("Latest private phrase")
                    .child(preview(self.phrase.as_deref().unwrap_or("—")))
                    .child("To go live, stop this preview and review live access.");
            }
            if api && self.grant.is_none() {
                body = body.child(line().child(btn(AllowStop, "Allow one API stop · 30 s")));
            }
        } else if self.review == Some(Mode::Live) {
            body=body.child(div().text_color(crate::theme::chrome(0xffcb78))
                .child("LIVE · New phrases appear automatically on audience outputs and may be recorded or broadcast. Recognition can be wrong. Obtain permission before starting."))
                .child(line().child(btn(Confirm(Mode::Live),"Start LIVE microphone")).child(btn(Cancel,"Cancel")));
        } else if self.review == Some(Mode::Private) {
            body=body.child("PRIVATE · Start microphone recognition on this desk only. Stop to discard text. Confirm everyone in range consents.");
            if self.grant.is_none() {
                body = body.child(
                    line()
                        .child(btn(Confirm(Mode::Private), "Start private microphone"))
                        .when(api, |row| {
                            row.child(btn(AllowStart, "Allow one API mic start · 30 s"))
                        })
                        .child(btn(Cancel, "Cancel")),
                );
            }
        } else {
            body = body.child(
                line()
                    .child(btn(Review(Mode::Private), "Review private preview"))
                    .child(btn(Review(Mode::Live), "Review live captions")),
            );
        }
        if self.grant.is_some() {
            body = body.child(
                line()
                    .child(if self.active() {
                        "One API stop allowed for 30 seconds."
                    } else {
                        "API may start this microphone for private preview once within 30 seconds."
                    })
                    .child(btn(Cancel, "Revoke")),
            );
        }
        body
    }
}

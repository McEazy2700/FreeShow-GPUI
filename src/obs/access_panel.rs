//! Local controls only. Permission buttons cannot be invoked via the API.
use super::{line, note};
use crate::{
    Desk,
    obs::{
        Tab,
        access::Decision,
        protocol::{OutputChange, State},
    },
    row,
    theme::chrome,
};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Div, SharedString, Stateful, prelude::*, px, rgb};
use std::time::Instant;

fn button(cx: &Context<Desk>, title: impl Into<SharedString>, op: Decision) -> Stateful<Div> {
    let title = title.into();
    let bg = match &op {
        Decision::Confirm(_) | Decision::Revoke | Decision::Scene(_, false) => 0x962339,
        Decision::Arm(_) => 0x744151,
        _ => 0x343c4e,
    };
    row()
        .id(SharedString::from(format!("obs-permission-{op:?}")))
        .h(px(29.))
        .px_2()
        .rounded_sm()
        .bg(rgb(bg))
        .flex_none()
        .cursor_pointer()
        .hover(|d| d.bg(chrome(0x545b6b)))
        .child(title)
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            let result = d.grant_obs(op.clone());
            d.obs.message = result.err().map_or(String::new(), |e| e.to_string());
            cx.notify();
        }))
}
impl Desk {
    fn grant_obs(&mut self, op: Decision) -> Result<()> {
        if matches!(op, Decision::Revoke) {
            self.obs.remote = Default::default();
            return Ok(());
        }
        self.guard_obs_permissions();
        ensure!(
            self.api_running() && !self.locked && self.page == "OBS" && self.obs.tab == Tab::Access,
            "Connect the API and unlock OBS controls"
        );
        let obs = &mut self.obs;
        ensure!(
            obs.client.is_some() && obs.confirmation.0.is_none(),
            "Finish the local action first"
        );
        let state = obs.state.as_ref().context("Waiting for OBS")?;
        obs.remote
            .decide(op, &self.api.obs_session, state, Instant::now())
    }

    pub(in crate::obs) fn obs_remote_badge(&self, head: Div, cx: &Context<Self>) -> Div {
        if self.obs.remote.active() {
            head.child(button(cx, "Revoke OBS", Decision::Revoke).h_full().ml_1())
        } else {
            head
        }
    }

    pub(in crate::obs) fn obs_remote_panel(
        &self,
        mut body: Stateful<Div>,
        s: &State,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        if !self.api_running() {
            return body.child(note(
                "Start the local API in Settings before allowing any remote OBS controls.",
            ));
        }
        if self.locked {
            return body.child(note("Unlock output to allow OBS commands."));
        }
        let grants = &self.obs.remote;
        body=body.child(note("Clients with this API password can put allowed scenes on air. Permissions end on lock, Edit, disconnect or Stop API."));
        if let Some(approval) = &grants.pending {
            let warning = match approval.change {
                OutputChange::Stream(true) => {
                    "A connected client could go LIVE to your configured audience."
                }
                OutputChange::Stream(false) => "A connected client could END your livestream.",
                OutputChange::Record(true) => {
                    "A connected client could RECORD your OBS program to disk."
                }
                OutputChange::Record(false) => "A connected client could STOP your OBS recording.",
                OutputChange::Pause(_) => return body,
            };
            return body
                .child(note(format!("Program • {}", approval.scene)))
                .child(note(warning).text_color(rgb(0xffbf83)))
                .child(
                    line()
                        .child(button(cx, "Cancel", Decision::Cancel))
                        .child(button(
                            cx,
                            format!("Allow once • {} • 60 seconds", approval.change.label()),
                            Decision::Confirm(approval.change),
                        )),
                );
        }
        if let Some(permit) = &grants.permit {
            return body
                .child(
                    note(format!(
                        "API allowed once • {} • Program {} • {} s left",
                        permit.change.label(),
                        permit.scene,
                        permit
                            .expires
                            .saturating_duration_since(Instant::now())
                            .as_secs()
                            + 1
                    ))
                    .text_color(rgb(0xffbf83)),
                )
                .child(line().child(button(cx, "Revoke permission", Decision::Cancel)));
        }
        let mut outputs = line();
        for op in [
            OutputChange::Stream(true),
            OutputChange::Stream(false),
            OutputChange::Record(true),
            OutputChange::Record(false),
        ] {
            if op.allowed(s) {
                outputs = outputs.child(button(
                    cx,
                    format!("Review • {}", op.label()),
                    Decision::Arm(op),
                ));
            }
        }
        body=body.child(note("Livestream and recording • Review and confirm one command for this program scene."))
            .child(outputs)
            .child(note("Program scenes • A client can switch to each allowed scene until you revoke its permission."));
        for scene in &s.scenes {
            let allowed = grants.scenes.contains(scene);
            body = body.child(
                line()
                    .child(gpui::div().flex_1().min_w_0().child(scene.clone()))
                    .child(button(
                        cx,
                        if allowed {
                            "Revoke scene"
                        } else {
                            "Allow scene"
                        },
                        Decision::Scene(scene.clone(), !allowed),
                    )),
            );
        }
        body
    }
}

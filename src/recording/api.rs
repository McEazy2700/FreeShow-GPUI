//! A local click binds a short-lived, single-use approval to the current
//! review or active recording. API callers cannot choose a path or device.
use super::{Action, Desk, Review, control};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Div, ParentElement, Styled, rgb};
use serde_json::Value;
use std::time::{Duration, Instant};

const LIFETIME: Duration = Duration::from_secs(30);

pub(crate) struct Grant<T> {
    issued: Instant,
    generation: u64,
    target: T,
}
impl<T> Grant<T> {
    pub(crate) fn new(generation: u64, target: T) -> Self {
        Self {
            issued: Instant::now(),
            generation,
            target,
        }
    }
    pub(crate) fn current(&self, generation: Option<u64>, now: Instant) -> bool {
        generation == Some(self.generation)
            && now
                .checked_duration_since(self.issued)
                .is_some_and(|elapsed| elapsed < LIFETIME)
    }
    pub(crate) fn redeem(self, generation: u64, queued: Instant, now: Instant) -> Result<T> {
        ensure!(
            self.current(Some(generation), now) && queued > self.issued && queued <= now,
            "Request must follow a recent local review"
        );
        Ok(self.target)
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub(crate) enum MicCommand {
    Input(bool),
    Wav(Option<bool>),
}
impl MicCommand {
    pub(crate) fn validate(self, recording: bool, active: bool) -> Result<()> {
        ensure!(
            match self {
                Self::Input(start) => !recording && start != active,
                Self::Wav(value) => recording && value != Some(active),
            },
            "Review the correct microphone action first"
        );
        Ok(())
    }
}
#[derive(Debug, PartialEq)]
pub(crate) enum ApiRequest {
    Output { start: bool, id: Option<String> },
    Mic(MicCommand),
}
impl ApiRequest {
    pub(crate) fn parse(data: &Value) -> Result<Self> {
        let obj = data.as_object().context("Invalid recording request")?;
        let action = data["action"]
            .as_str()
            .context("Missing recording action")?;
        let fields = |extra| {
            ensure!(
                obj.keys()
                    .all(|k| matches!(k.as_str(), "action" | "id") || Some(k.as_str()) == extra),
                "Unsupported recording field"
            );
            Ok::<_, anyhow::Error>(())
        };
        let id = obj
            .get("id")
            .map(|v| v.as_str().context("Invalid recording target"))
            .transpose()?;
        match action {
            "start_output_recording" | "stop_output_recording" => {
                fields(None)?;
                ensure!(
                    id.is_none_or(|s| s == "audience"
                        || (s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit()))),
                    "Choose a visible audience output"
                );
                Ok(Self::Output {
                    start: action == "start_output_recording",
                    id: id.map(str::to_owned),
                })
            }
            "start_microphone" | "stop_microphone" => {
                fields(Some("name"))?;
                ensure!(id == Some("main"), "Use the reviewed input");
                // Upstream accepts a display label. It never selects hardware
                // and is intentionally neither reflected nor persisted here.
                if let Some(name) = obj.get("name") {
                    ensure!(
                        name.as_str().is_some_and(|s| s.len() <= 128
                            && !s
                                .chars()
                                .any(|c| c.is_control() || matches!(c, '/' | '\\' | ':'))),
                        "Invalid microphone label"
                    );
                }
                Ok(Self::Mic(MicCommand::Input(action == "start_microphone")))
            }
            "toggle_audio_recording" => {
                fields(Some("value"))?;
                ensure!(
                    matches!(id, None | Some("main")),
                    "Only the reviewed microphone WAV is supported"
                );
                let value = match obj.get("value") {
                    None => None,
                    Some(Value::Bool(b)) => Some(*b),
                    Some(Value::String(s)) if s == "true" || s == "false" => Some(s == "true"),
                    _ => anyhow::bail!("Use a boolean recording state"),
                };
                Ok(Self::Mic(MicCommand::Wav(value)))
            }
            _ => anyhow::bail!("Unknown recording command"),
        }
    }
}

#[derive(PartialEq)]
pub(super) enum Target {
    Start(Review, std::path::PathBuf),
    Stop(u64),
}

impl Desk {
    pub(crate) fn recording_generation(&self) -> Option<u64> {
        (!self.locked && self.api_running()).then(|| self.api_generation())
    }
    fn approved_output(&self, start: bool, id: Option<&str>, cx: &gpui::App) -> Result<Target> {
        ensure!(
            self.page == "Record" && !self.locked,
            "Open Record and unlock the desk"
        );
        let p = &self.recording;
        let (r, target) = if start {
            ensure!(
                p.session.is_none() && p.selecting.is_none(),
                "Recorder busy"
            );
            let r = p.review.as_ref().context("Review the recording first")?;
            ensure!(
                r.index == p.index
                    && r.fps == p.rate()
                    && r.mic == p.mic
                    && (r.mic.is_none() || r.mic == self.microphone.mp4_input()),
                "Review the new recording settings"
            );
            super::record::check(&r.path, r.fps)?;
            (
                r,
                Target::Start(r.clone(), crate::microphone::recording_folder(&r.path)?),
            )
        } else {
            let (r, session) = p.session.as_ref().context("No active recording")?;
            ensure!(!session.stopping(), "Recording is stopping");
            (r, Target::Stop(p.serial))
        };
        ensure!(
            self.record_target(r.index, cx) == Some(r.window)
                && r.title == self.displays.title(r.index),
            "Output changed. Review again."
        );
        if let Some(id) = id {
            ensure!(
                self.displays.route_state(id)?.0 == r.index,
                "Wrong recording target"
            );
        }
        Ok(target)
    }
    pub(super) fn grant_output(&mut self, start: bool, cx: &gpui::App) -> Result<()> {
        self.recording.grant = None;
        ensure!(cfg!(windows), "MP4 recording requires Windows");
        let generation = self
            .recording_generation()
            .context("Enable the local API first")?;
        let target = self.approved_output(start, None, cx)?;
        self.recording.grant = Some(Grant::new(generation, target));
        Ok(())
    }
    pub(crate) fn api_recording(
        &mut self,
        request: ApiRequest,
        queued: Instant,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let generation = self
            .recording_generation()
            .context("Local API unavailable")?;
        let now = Instant::now();
        // A failed attempt also spends the approval. Refresh the local
        // controls even if a changed target or a backend error rejects it.
        cx.notify();
        match request {
            ApiRequest::Mic(command) => {
                ensure!(self.page == "Microphone", "Open Microphone first");
                self.microphone
                    .api_control(command, generation, queued, now)?;
                self.tick_visualizers(cx);
            }
            ApiRequest::Output { start, id } => {
                let grant = self
                    .recording
                    .grant
                    .take()
                    .context("Approve the recording action first")?;
                let expected = grant.redeem(generation, queued, now)?;
                let current = self.approved_output(start, id.as_deref(), cx)?;
                ensure!(
                    current == expected,
                    "Recording action changed. Review again."
                );
                self.record_action(if start { Action::Confirm } else { Action::Stop }, cx)?;
            }
        }
        Ok(())
    }

    pub(super) fn output_permissions(&self, start: bool, cx: &Context<Self>) -> Div {
        let mut line = crate::row().flex_wrap().gap_2();
        if !cfg!(windows) || self.recording_generation().is_none() {
            return line;
        }
        if self.recording.grant.is_some() {
            line = line
                .child(control(cx, "Revoke API permission", Action::Revoke))
                .child(gpui::div().text_color(rgb(0xffcf88)).child(if start {
                    "API start allowed once • Leave this page to revoke"
                } else {
                    "API stop allowed once • Leave this page to revoke"
                }));
        } else {
            line=line.child(control(cx,if start {"Allow API start once"}else{"Allow API stop once"},Action::Allow(start)))
                .child(if start {
                    "Any authenticated local client can start this exact recording for the next 30 seconds."
                } else {
                    "Any authenticated local client can stop and save this recording for the next 30 seconds."
                });
        }
        line
    }
}

#[cfg(test)]
mod tests {
    use super::{ApiRequest, Grant, LIFETIME, MicCommand, Target};
    use serde_json::json;
    use std::time::{Duration, Instant};
    #[test]
    fn recording_request_cannot_name_a_device_path_or_private_window() {
        for data in [
            json!({"action":"start_output_recording","id":"stage"}),
            json!({"action":"start_output_recording","id":null}),
            json!({"action":"stop_output_recording","id":1}),
            json!({"action":"start_output_recording","id":"audience","microphone":true}),
            json!({"action":"start_output_recording","path":"/tmp/silent.mp4"}),
            json!({"action":"start_output_recording","fps":60}),
            json!({"action":"start_microphone"}),
            json!({"action":"stop_microphone","id":"other"}),
            json!({"action":"start_microphone","id":"main","name":"file:///secret"}),
            json!({"action":"start_microphone","id":"main","name":"a\nb"}),
            json!({"action":"start_microphone","id":"main","deviceIndex":0}),
            json!({"action":"start_microphone","id":"main","monitor":true}),
            json!({"action":"stop_microphone","id":"main","name":true}),
            json!({"action":"toggle_audio_recording","id":"deck_a"}),
            json!({"action":"toggle_audio_recording","value":null}),
            json!({"action":"toggle_audio_recording","value":"yes"}),
            json!({"action":"toggle_audio_recording","value":1}),
            json!({"action":"toggle_audio_recording","value":{},"file":"song"}),
        ] {
            assert!(ApiRequest::parse(&data).is_err(), "{data}");
        }
    }

    #[test]
    fn reviewed_targets_accept_ids_and_explicit_states_but_do_not_promote_a_meter_to_wav() {
        let id = crate::show::id();
        assert_eq!(
            ApiRequest::parse(&json!({"action":"start_output_recording","id":id})).unwrap(),
            ApiRequest::Output {
                start: true,
                id: Some(id)
            }
        );
        assert_eq!(
            ApiRequest::parse(&json!({"action":"stop_output_recording"})).unwrap(),
            ApiRequest::Output {
                start: false,
                id: None
            }
        );
        assert_eq!(
            ApiRequest::parse(&json!({"action":"start_microphone","id":"main","name":"ALPHA"}))
                .unwrap(),
            ApiRequest::Mic(MicCommand::Input(true))
        );
        for start in [true, false] {
            for value in [json!(start), json!(start.to_string())] {
                let cmd =
                    ApiRequest::parse(&json!({"action":"toggle_audio_recording","value":value}))
                        .unwrap();
                assert_eq!(cmd, ApiRequest::Mic(MicCommand::Wav(Some(start))));
            }
            assert!(MicCommand::Input(start).validate(false, !start).is_ok());
            assert!(MicCommand::Input(start).validate(true, !start).is_err());
            assert!(
                MicCommand::Wav(Some(start))
                    .validate(false, !start)
                    .is_err()
            );
            assert!(MicCommand::Wav(Some(start)).validate(true, start).is_err());
            assert!(MicCommand::Wav(None).validate(true, start).is_ok());
        }
        assert_eq!(
            ApiRequest::parse(&json!({"action":"toggle_audio_recording"})).unwrap(),
            ApiRequest::Mic(MicCommand::Wav(None))
        );
    }

    #[test]
    fn approval_rejects_early_or_expired_calls_and_restarted_listeners() {
        let queued = Instant::now();
        let issued = queued + Duration::from_millis(1);
        let grant = || Grant {
            issued,
            generation: 34,
            target: Target::Stop(72),
        };
        let now = issued + Duration::from_secs(1);
        assert!(!grant().current(None, now));
        assert!(!grant().current(Some(34), queued));
        assert!(grant().redeem(34, queued, now).is_err());
        assert!(grant().redeem(34, issued, now).is_err());
        assert!(grant().redeem(34, now, issued + LIFETIME).is_err());
        assert!(grant().redeem(35, now, now).is_err());
        assert!(
            grant()
                .redeem(34, now + Duration::from_secs(1), now)
                .is_err()
        );
        let consent = grant().redeem(34, now, now).unwrap();
        assert!(consent == Target::Stop(72));
        assert!(consent != Target::Stop(73));
        let mut p = super::super::Panel {
            grant: Some(grant()),
            ..Default::default()
        };
        p.guard(false);
        assert!(p.grant.is_none());
    }
}

#[cfg(test)]
impl Desk {
    // Called from the existing isolated operator scenario with an actual
    // audience and a private stage open. Never calls the encoder.
    pub(super) fn exercise_record_consent(&mut self, cx: &mut Context<Self>) {
        let target = self.approved_output(true, Some("audience"), cx).unwrap();
        assert!(self.approved_output(true, Some("stage"), cx).is_err());
        assert!(self.approved_output(false, None, cx).is_err());
        assert!(self.approved_output(true, Some("missing"), cx).is_err());
        self.recording.grant = Some(Grant::new(self.api_generation(), target));
        // A new selection must clear the local grant and reviewed filename.
        self.record_action(Action::Rate(30), cx).unwrap();
        assert!(self.recording.grant.is_none() && self.recording.review.is_none());
    }
}

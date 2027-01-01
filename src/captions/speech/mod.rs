//! The microphone belongs to the visible operator console. Only a separate
//! locally confirmed live session can send a phrase to the shared Display.
#[cfg(test)]
mod tests;
mod view;
use super::{Feed, Panel, track::validate};
use crate::{Desk, recording::Grant};
use anyhow::{Context as _, Result, ensure};
use freeshow_media::speech::{self, Devices, Session};
use serde_json::Value;
use std::{sync::Arc, thread::JoinHandle, time::Instant};

#[derive(Clone, Copy, PartialEq, Debug)]
pub(crate) struct SpeechRequest(Option<bool>);
impl SpeechRequest {
    pub(crate) fn parse(data: &Value) -> Result<Self> {
        let fields = data.as_object().context("Invalid speech command")?;
        ensure!(
            data["action"] == "smart_toggle_stt"
                && fields
                    .keys()
                    .all(|k| matches!(k.as_str(), "action" | "value")),
            "Use only the reviewed speech session"
        );
        Ok(Self(match fields.get("value") {
            None => None,
            Some(Value::Bool(b)) => Some(*b),
            Some(Value::String(s)) if matches!(s.as_str(), "true" | "false") => Some(s == "true"),
            _ => anyhow::bail!("Expected a boolean speech state"),
        }))
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Mode {
    Private,
    Live,
}
#[derive(Clone, Copy, Debug)]
pub(super) enum Action {
    Open,
    Close,
    Scan,
    Input,
    Engine,
    Review(Mode),
    Confirm(Mode),
    Cancel,
    AllowStart,
    AllowStop,
    Stop,
}

enum Worker {
    Native(Session),
    #[cfg(test)]
    Fixture {
        message: Option<String>,
        stopped: bool,
        finished: bool,
    },
}
impl Worker {
    fn stop(&mut self) {
        match self {
            Self::Native(s) => s.stop(),
            #[cfg(test)]
            Self::Fixture { stopped, .. } => *stopped = true,
        }
    }
    fn stopping(&self) -> bool {
        match self {
            Self::Native(s) => s.stopping(),
            #[cfg(test)]
            Self::Fixture { stopped, .. } => *stopped,
        }
    }
    fn listening(&self) -> bool {
        match self {
            Self::Native(s) => s.listening(),
            #[cfg(test)]
            Self::Fixture { stopped, .. } => !*stopped,
        }
    }
    fn finished(&self) -> bool {
        match self {
            Self::Native(s) => s.finished(),
            #[cfg(test)]
            Self::Fixture { finished, .. } => *finished,
        }
    }
    fn take(&mut self) -> Option<String> {
        match self {
            Self::Native(s) => s.take(),
            #[cfg(test)]
            Self::Fixture { message, .. } => message.take(),
        }
    }
    fn close(self) -> Result<()> {
        match self {
            Self::Native(s) => s.close(),
            #[cfg(test)]
            Self::Fixture { .. } => Ok(()),
        }
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Permit {
    Private(u64),
    Stop(u64),
}

#[derive(Default)]
pub(super) struct Console {
    pub(super) open: bool,
    scan: Option<JoinHandle<Result<Devices>>>,
    devices: Option<Devices>,
    engine: usize,
    input: usize,
    review: Option<Mode>,
    serial: u64,
    grant: Option<Grant<Permit>>,
    worker: Option<Worker>,
    live: bool,
    listening: bool,
    phrase: Option<String>,
}
impl Console {
    pub(super) fn active(&self) -> bool {
        self.worker.is_some()
    }
    pub(super) fn stopping(&self) -> bool {
        self.worker.as_ref().is_some_and(Worker::stopping)
    }
    fn invalidate(&mut self) {
        self.review = None;
        self.grant = None;
        self.serial = self.serial.wrapping_add(1);
    }
    fn stop(&mut self, close: bool) {
        self.invalidate();
        self.live = false;
        self.listening = false;
        self.phrase = None;
        if let Some(worker) = &mut self.worker {
            worker.stop();
        }
        if close {
            self.open = false;
            self.devices = None;
            self.scan = None; // A detached enumeration never opens a microphone.
            self.engine = 0;
            self.input = 0;
        }
    }
    fn selected(&self) -> Result<(&speech::Choice, &speech::Choice)> {
        let d = self
            .devices
            .as_ref()
            .context("Scan the available devices")?;
        Ok((
            d.engines
                .get(self.engine)
                .context("Choose a desktop speech engine")?,
            d.inputs.get(self.input).context("Choose an input")?,
        ))
    }
    fn start(&mut self, mode: Mode) -> Result<()> {
        ensure!(
            self.open && self.review == Some(mode) && !self.active() && self.scan.is_none(),
            "Review the microphone and audience mode first"
        );
        self.invalidate();
        let (engine, mic) = self.selected()?;
        let session = Session::start(engine.clone(), mic.clone())
            .map_err(|_| anyhow::anyhow!("Could not start offline speech"))?;
        self.worker = Some(Worker::Native(session));
        self.live = mode == Mode::Live;
        self.phrase = None;
        self.listening = false;
        Ok(())
    }
    fn redeem(
        &mut self,
        cmd: SpeechRequest,
        generation: u64,
        queued: Instant,
        now: Instant,
    ) -> Result<bool> {
        let grant = self
            .grant
            .take()
            .context("Approve this speech action locally first")?;
        let target = grant.redeem(generation, queued, now)?;
        let start = cmd.0.unwrap_or(!self.active());
        ensure!(
            self.open
                && !self.stopping()
                && start != self.active()
                && if start {
                    self.review == Some(Mode::Private) && target == Permit::Private(self.serial)
                } else {
                    target == Permit::Stop(self.serial)
                },
            "Speech approval no longer applies"
        );
        Ok(start)
    }
}

impl Panel {
    pub(super) fn stop_speech(&mut self, close: bool) {
        if self.speech.live {
            self.feed = None;
        }
        self.speech.stop(close);
    }
    pub(crate) fn close_speech(&mut self) {
        self.stop_speech(true);
        if let Some(worker) = self.speech.worker.take() {
            let _ = worker.close();
        }
    }
    fn poll_speech(
        &mut self,
        visible: bool,
        generation: Option<u64>,
        timeout: u8,
        now: Instant,
    ) -> bool {
        let mut changed = false;
        if !visible && self.speech.open {
            self.stop_speech(true);
            changed = true;
        }
        let s = &mut self.speech;
        if s.grant
            .as_ref()
            .is_some_and(|g| !g.current(generation, now))
        {
            s.invalidate();
            self.note = "API speech permission expired.".into();
            changed = true;
        }
        if s.scan.as_ref().is_some_and(JoinHandle::is_finished) {
            s.devices = s.scan.take().and_then(|t| t.join().ok()?.ok());
            self.note = match &s.devices {
                None => "Could not list Windows speech devices.",
                Some(d) if d.engines.is_empty() => {
                    "No supported Microsoft desktop speech language installed."
                }
                Some(d) if d.inputs.is_empty() => {
                    "No unambiguous microphone found. Check Windows sound settings."
                }
                Some(_) => "Select a language and microphone, then review access.",
            }
            .into();
            changed = true;
        }
        let Some(worker) = s.worker.as_mut() else {
            return changed;
        };
        if worker.finished() {
            let stopping = worker.stopping();
            let failed = s.worker.take().is_some_and(|w| w.close().is_err());
            let open = s.open;
            self.stop_speech(!open);
            if open {
                self.note=if stopping {"Speech microphone off."}
                    else if failed {"Speech unavailable. Check the selected input, language and Windows privacy settings."}
                    else {"Speech session ended. Review again to restart."}.into();
            }
            return true;
        }
        if worker.stopping() || !s.open || !visible {
            return changed;
        }
        let listening = worker.listening();
        if s.listening != listening {
            s.listening = listening;
            changed = true;
        }
        let Some(phrase) = worker.take() else {
            return changed;
        };
        if validate(&phrase).is_err() {
            self.note = "Skipped an invalid or overlong speech result.".into();
            return true;
        }
        self.note.clear();
        if s.live {
            self.feed = Some(Feed::Manual {
                text: Arc::from(phrase.trim()),
                started: now,
                timeout: Some(timeout),
            });
        } else {
            s.phrase = Some(phrase);
        }
        true
    }
}

impl Desk {
    pub(super) fn tick_speech(&mut self) -> bool {
        let s = &self.captions.speech;
        if !s.open && !s.active() {
            return false;
        }
        let visible = !self.locked && self.page == "Captions";
        let generation = if s.grant.is_some() {
            self.recording_generation()
        } else {
            None
        };
        let timeout = if s.live { self.caption_timeout() } else { 5 };
        self.captions
            .poll_speech(visible, generation, timeout, Instant::now())
    }
    pub(crate) fn api_speech(&mut self, cmd: SpeechRequest, queued: Instant) -> Result<()> {
        let generation = self.recording_generation().context("Local API inactive")?;
        ensure!(
            self.page == "Captions" && self.captions.speech.open && !self.locked,
            "Open speech in Captions and unlock the desk"
        );
        if self
            .captions
            .speech
            .redeem(cmd, generation, queued, Instant::now())?
        {
            ensure!(
                self.captions.feed.is_none(),
                "Stop the current captions first"
            );
            self.captions.speech.start(Mode::Private)?;
        } else {
            self.captions.stop_speech(false);
        }
        Ok(())
    }
    pub(super) fn speech_action(&mut self, action: Action) -> Result<()> {
        use self::Action::*;
        if matches!(action, Stop | Close) {
            self.captions.stop_speech(matches!(action, Close));
            return Ok(());
        }
        ensure!(
            !self.locked && self.page == "Captions",
            "Open Captions and unlock first"
        );
        let generation = self.recording_generation();
        let panel = &mut self.captions;
        let s = &mut panel.speech;
        if matches!(action, Open) {
            ensure!(
                cfg!(windows) && !s.active() && !panel.picking && panel.feed.is_none(),
                "Stop captions before reviewing Windows speech"
            );
            s.open = true;
            return Ok(());
        }
        ensure!(s.open, "Review speech first");
        if matches!(action, Cancel) {
            s.invalidate();
            return Ok(());
        }
        if matches!(action, AllowStop) {
            ensure!(s.active() && !s.stopping(), "No speech input to stop");
            s.grant = Some(Grant::new(
                generation.context("Enable the local API first")?,
                Permit::Stop(s.serial),
            ));
            return Ok(());
        }
        ensure!(
            !s.active() && panel.feed.is_none() && s.scan.is_none(),
            "Stop the current feed first"
        );
        match action {
            Scan => {
                s.invalidate();
                s.engine = 0;
                s.input = 0;
                s.devices = None;
                s.scan = Some(
                    std::thread::Builder::new()
                        .name("speech-devices".into())
                        .spawn(speech::devices)?,
                );
            }
            Input | Engine => {
                s.invalidate();
                let devices = s.devices.as_ref().context("Scan devices first")?;
                if matches!(action, Input) {
                    s.input = (s.input + 1) % devices.inputs.len().max(1);
                } else {
                    s.engine = (s.engine + 1) % devices.engines.len().max(1);
                }
            }
            Review(mode) => {
                s.selected()?;
                s.invalidate();
                s.review = Some(mode);
            }
            Confirm(mode) => s.start(mode)?,
            AllowStart => {
                ensure!(
                    s.review == Some(Mode::Private),
                    "Review private speech first"
                );
                s.selected()?;
                s.grant = Some(Grant::new(
                    generation.context("Enable the local API first")?,
                    Permit::Private(s.serial),
                ));
            }
            Open | Close | Stop | AllowStop | Cancel => unreachable!(),
        }
        Ok(())
    }
}

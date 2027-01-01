//! No app-wide commands for microphone actions. Only this operator page
//! can authorize a new session. The global header offers Stop at all times.
use super::*;
use device::{Devices, Request, Session};
use signal::{MUTE, PAUSE};
use std::{
    sync::atomic::Ordering::{AcqRel, Acquire, Release},
    thread::JoinHandle,
};
mod api;
pub(crate) use api::recording_folder;
mod device;
pub(crate) mod mp4;
mod signal;
mod spectrum;
#[cfg(test)]
mod tests;
mod view;
mod wav;

pub(super) struct Panel {
    scan: Option<JoinHandle<Result<Devices>>>,
    devices: Devices,
    input: usize,
    headphones: Option<usize>,
    gain: u32,
    path: Option<PathBuf>,
    dialog: Option<u64>,
    serial: u64,
    review: Option<Request>,
    review_visuals: bool,
    grant: Option<crate::recording::Grant<api::Target>>,
    session: Option<Session>,
    peak: [u32; 2],
    message: String,
}
impl Default for Panel {
    fn default() -> Self {
        Self {
            scan: None,
            devices: Devices::default(),
            input: 0,
            headphones: None,
            gain: 100,
            path: None,
            dialog: None,
            serial: 0,
            review: None,
            review_visuals: false,
            grant: None,
            session: None,
            peak: [0; 2],
            message: String::new(),
        }
    }
}
#[derive(Debug, Clone, Copy)]
enum Action {
    Allow(bool),
    Revoke,
    Scan,
    Input,
    NextOutput,
    Off,
    Choose,
    Clear,
    Review,
    Start,
    Cancel,
    Gain(i32),
    Mute,
    Pause,
    Stop,
    Disable,
    ReviewVisuals,
    ConfirmVisuals,
    CancelVisuals,
    DisableVisuals,
}
impl Panel {
    fn source(&self) -> Option<&signal::Control> {
        let c = &*self.session.as_ref()?.control;
        (c.spectrum.enabled()
            && c.running.load(Acquire)
            && !c.stop.load(Acquire)
            && !c.input_failed.load(Acquire)
            && c.state.load(Acquire) & (PAUSE | MUTE) == 0)
            .then_some(c)
    }
    pub(crate) fn visual_active(&self) -> bool {
        self.source().is_some()
    }
    pub(crate) fn visual_bands(&self, now: std::time::Instant) -> Option<[f32; 128]> {
        let c = self.source()?;
        c.spectrum.read(c.state.load(Acquire), now)
    }
    fn request(&self) -> Result<Request> {
        ensure!(
            self.session.is_none() && self.dialog.is_none() && self.scan.is_none(),
            "Microphone is busy"
        );
        let input = self
            .devices
            .inputs
            .get(self.input)
            .ok_or_else(|| anyhow::anyhow!("Scan and choose a microphone"))?
            .clone();
        let output = self
            .headphones
            .map(|i| {
                self.devices
                    .outputs
                    .get(i)
                    .cloned()
                    .ok_or_else(|| anyhow::anyhow!("Choose headphones"))
            })
            .transpose()?;
        Ok(Request {
            input,
            output,
            path: self.path.clone(),
        })
    }
    pub(super) fn guard(&mut self, active: bool) {
        if !active {
            self.grant = None;
            self.review_visuals = false;
            self.dialog = None;
            self.review = None;
            if self.session.is_none() {
                self.headphones = None;
                self.path = None;
            }
        }
    }
    fn complete(&mut self) -> Result<()> {
        let Some(session) = self.session.take() else {
            return Ok(());
        };
        self.grant = None;
        self.review_visuals = false;
        session.control.spectrum.set(false);
        let path = self.path.take();
        self.headphones = None;
        self.gain = 100;
        self.peak = [0; 2];
        let c = session.control.clone();
        let result = session.finish();
        let total = c.total.load(Acquire);
        let rate = c.rate.load(Acquire).max(1);
        let lost = c.lost.load(Acquire);
        let clipped = c.clipped.load(Acquire);
        let skips = c.monitor_skips.load(Acquire);
        let time = elapsed(total, rate);
        let info = format!(
            "{time} • {lost} frames lost • {clipped} clipped samples • {skips} monitor frames skipped"
        );
        match result {
            Ok(()) => {
                self.message = match path {
                    Some(p) => format!("Saved {} • {info}", p.display()),
                    None => format!("Microphone stopped • {info}"),
                };
                Ok(())
            }
            Err(e) => {
                let note = path
                    .map(|p| format!(" • Check {} for a partial take", p.display()))
                    .unwrap_or_default();
                self.message = format!("Microphone stopped • {e:#}{note} • {info}");
                anyhow::bail!("{}", self.message)
            }
        }
    }
    pub(super) fn close(&mut self) -> Result<()> {
        self.grant = None;
        self.dialog = None;
        self.review = None;
        self.complete()
    }
    fn act(&mut self, action: Action, locked: bool, visible: bool) -> Result<()> {
        self.grant = None;
        if matches!(action, Action::Revoke) {
            return Ok(());
        }
        if matches!(action, Action::Stop) {
            self.review_visuals = false;
            if let Some(session) = &self.session {
                session.control.spectrum.set(false);
                session.stop();
            }
            return Ok(());
        }
        ensure!(visible, "Open Microphone first");
        if let Some(session) = &self.session {
            let c = &session.control;
            ensure!(!c.stop.load(Acquire), "Microphone is stopping");
            let state = c.state.load(Acquire);
            let confirm = std::mem::take(&mut self.review_visuals);
            match action {
                Action::ReviewVisuals | Action::ConfirmVisuals => {
                    ensure!(
                        !locked
                            && c.running.load(Acquire)
                            && !c.input_failed.load(Acquire)
                            && state & (MUTE | PAUSE) == 0,
                        "Unlock and resume the microphone first"
                    );
                    ensure!(!c.spectrum.enabled(), "The visualizer is already active");
                    if matches!(action, Action::ReviewVisuals) {
                        self.review_visuals = true;
                    } else {
                        ensure!(confirm, "Review the visualizer first");
                        c.spectrum.set(true);
                    }
                }
                Action::DisableVisuals => c.spectrum.set(false),
                Action::CancelVisuals => {}
                Action::Disable => c.monitor.store(false, Release),
                Action::Mute if !locked || state & MUTE == 0 => c.change(MUTE),
                Action::Pause if !locked || state & PAUSE == 0 => c.change(PAUSE),
                Action::Gain(by) if !locked => {
                    self.gain = (self.gain as i32 + by).clamp(0, 200) as u32;
                    c.gain.store(self.gain, Release);
                }
                _ => anyhow::bail!("Unlock before adjusting the microphone"),
            }
            return Ok(());
        }
        ensure!(
            !locked && self.scan.is_none() && self.dialog.is_none(),
            "Unlock or wait for the current operation"
        );
        self.message.clear();
        if matches!(action, Action::Start) {
            let approval = self.review.take();
            let request = self.request()?;
            ensure!(
                approval.as_ref() == Some(&request),
                "Review the microphone settings first"
            );
            self.session = Some(Session::start(request, self.gain)?);
            return Ok(());
        }
        self.review = None;
        match action {
            Action::Scan => {
                self.input = 0;
                self.devices = Devices::default();
                self.headphones = None;
                self.scan = Some(device::scan()?);
            }
            Action::Input if !self.devices.inputs.is_empty() => {
                self.input = (self.input + 1) % self.devices.inputs.len();
                self.headphones = None;
                self.gain = 100;
            }
            Action::NextOutput if !self.devices.outputs.is_empty() => {
                self.headphones = Some(
                    self.headphones
                        .map_or(0, |i| (i + 1) % self.devices.outputs.len()),
                );
            }
            Action::Off => self.headphones = None,
            Action::Clear => self.path = None,
            Action::Review => self.review = Some(self.request()?),
            Action::Cancel => {}
            _ => anyhow::bail!("Scan audio devices first"),
        }
        Ok(())
    }
}
fn elapsed(frames: u64, rate: u32) -> String {
    let secs = frames / u64::from(rate.max(1));
    format!("{:02}:{:02}:{:02}", secs / 3600, secs / 60 % 60, secs % 60)
}

impl Desk {
    fn choose_recording(&mut self, cx: &mut Context<Self>) -> Result<()> {
        ensure!(
            self.page == "Microphone" && !self.locked,
            "Unlock and open Microphone first"
        );
        let m = &mut self.microphone;
        m.grant = None;
        m.request()?;
        m.review = None;
        m.path = None;
        m.message.clear();
        m.serial = m.serial.wrapping_add(1);
        let id = m.serial;
        m.dialog = Some(id);
        let name = chrono::Local::now()
            .format("FreeShow-%Y%m%d-%H%M%S.wav")
            .to_string();
        let rx = cx.prompt_for_new_path(
            &dirs::audio_dir()
                .or_else(dirs::document_dir)
                .unwrap_or_else(home),
            Some(&name),
        );
        cx.spawn(async move |this, cx| {
            let result = rx.await;
            let _ = this.update(cx, |desk, cx| {
                let p = &mut desk.microphone;
                if p.dialog != Some(id) {
                    return;
                }
                p.dialog = None;
                if desk.page == "Microphone" && !desk.locked && p.session.is_none() {
                    match result {
                        Ok(Ok(Some(mut path))) => {
                            if path.extension().is_none() {
                                path.set_extension("wav");
                            }
                            match wav::validate(&path) {
                                Ok(()) => p.path = Some(path),
                                Err(e) => p.message = e.to_string(),
                            }
                        }
                        Ok(Err(e)) => p.message = e.to_string(),
                        _ => {}
                    }
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
    pub(super) fn tick_microphone(&mut self, cx: &mut Context<Self>) {
        if self.microphone.grant.as_ref().is_some_and(|g| {
            self.page != "Microphone" || !g.current(self.recording_generation(), Instant::now())
        }) {
            self.microphone.grant = None;
            cx.notify();
        }
        let p = &mut self.microphone;
        if p.scan.as_ref().is_some_and(JoinHandle::is_finished)
            && let Some(job) = p.scan.take()
        {
            match job.join() {
                Ok(Ok(devices)) => {
                    if devices.inputs.is_empty() {
                        p.message =
                            "No microphone found. Check device access and scan again.".into();
                    }
                    p.devices = devices;
                }
                Ok(Err(e)) => p.message = e.to_string(),
                Err(_) => p.message = "Audio scan interrupted".into(),
            }
            cx.notify();
        }
        if let Some(session) = &p.session {
            if session.finished() {
                let _ = p.complete();
                self.status = p.message.clone();
                cx.notify();
            } else {
                for (value, peak) in p.peak.iter_mut().zip(&session.control.peak) {
                    *value = peak.swap(0, AcqRel);
                }
                if self.page == "Microphone" {
                    cx.notify();
                }
            }
        }
    }
}

#[cfg(test)]
mod guard_tests {
    use super::{Action, Panel, device::Endpoint, elapsed};

    #[test]
    fn visualizers_require_a_second_local_approval_and_never_replay_muted_audio() {
        use std::time::Instant;
        let session = super::device::Session::synthetic();
        let mut callback = super::signal::capture::<i16>(session.control.clone(), 1, None, None);
        let mut panel = Panel {
            session: Some(session),
            ..Panel::default()
        };
        let samples = [0, 12000, 0, -12000].repeat(64);
        callback(&samples);
        assert!(panel.visual_bands(Instant::now()).is_none());
        assert!(panel.act(Action::ConfirmVisuals, false, true).is_err());
        assert!(panel.act(Action::ReviewVisuals, false, false).is_err());
        assert!(panel.act(Action::ReviewVisuals, true, true).is_err());
        panel.act(Action::ReviewVisuals, false, true).unwrap();
        panel.guard(false);
        assert!(panel.act(Action::ConfirmVisuals, false, true).is_err());
        panel.act(Action::ReviewVisuals, false, true).unwrap();
        panel.act(Action::ConfirmVisuals, false, true).unwrap();
        assert!(panel.visual_bands(Instant::now()).is_none());
        for action in [Action::Mute, Action::Pause] {
            callback(&samples);
            assert!(panel.visual_bands(Instant::now()).unwrap()[64] > 0.1);
            panel.act(action, true, true).unwrap();
            callback(&samples);
            assert!(!panel.visual_active());
            assert!(panel.act(action, true, true).is_err());
            panel.act(action, false, true).unwrap();
            assert!(panel.visual_bands(Instant::now()).is_none());
        }
        panel.act(Action::DisableVisuals, true, true).unwrap();
        callback(&samples);
        assert!(!panel.visual_active());
        panel.act(Action::ReviewVisuals, false, true).unwrap();
        panel.act(Action::ConfirmVisuals, false, true).unwrap();
        callback(&samples);
        panel.act(Action::Stop, true, false).unwrap();
        assert!(panel.visual_bands(Instant::now()).is_none());
    }

    #[test]
    fn no_automatic_start_and_selection_review_is_single_use() {
        let mut p = Panel::default();
        assert!(
            p.session.is_none() && p.scan.is_none() && p.path.is_none() && p.headphones.is_none()
        );
        p.devices.inputs.push(Endpoint {
            name: "Fixture".into(),
            index: 0,
        });
        p.devices.outputs.push(Endpoint {
            name: "Fixture output".into(),
            index: 0,
        });
        assert!(p.act(Action::Review, true, true).is_err());
        assert!(p.act(Action::Review, false, false).is_err());
        assert!(p.act(Action::Start, false, true).is_err());
        p.act(Action::Review, false, true).unwrap();
        p.headphones = Some(0);
        assert!(p.act(Action::Start, false, true).is_err());
        assert!(p.review.is_none() && p.session.is_none());
        p.act(Action::Review, false, true).unwrap();
        p.dialog = Some(5);
        p.guard(false);
        assert!(p.headphones.is_none() && p.review.is_none() && p.dialog.is_none());
        assert!(p.act(Action::Start, false, true).is_err());
        p.act(Action::Stop, true, false).unwrap();
        assert_eq!(elapsed(3723 * 48000, 48000), "01:02:03");
    }
}

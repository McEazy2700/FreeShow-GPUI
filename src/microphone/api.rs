//! The only remotely addressable input is the one the operator reviewed.
//! A WAV take and a meter session have different commands and grants.
use super::{Action, Panel, Request, signal::Control, wav};
use crate::recording::{Grant, MicCommand};
use anyhow::{Context, Result, ensure};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Weak, atomic::Ordering::Acquire},
    time::Instant,
};

/// Pin the reviewed folder as well as the original user-selected filename.
/// Windows checks the resolved drive type, including for mapped paths.
pub(crate) fn recording_folder(path: &Path) -> Result<PathBuf> {
    ensure!(
        path.is_absolute() && !path.to_string_lossy().starts_with("//"),
        "Choose a local folder"
    );
    #[cfg(windows)]
    wav::local_parent(path)?;
    let parent = path
        .parent()
        .context("Missing recording directory")?
        .canonicalize()?;
    ensure!(parent.is_dir(), "Select an existing directory");
    Ok(parent)
}

pub(super) enum Target {
    Start {
        request: Request,
        gain: u32,
        folder: Option<PathBuf>,
    },
    Stop {
        session: Weak<Control>,
        recording: bool,
    },
}
fn directory(request: &Request) -> Result<Option<PathBuf>> {
    request
        .path
        .as_deref()
        .map(|p| {
            wav::validate(p)?;
            recording_folder(p)
        })
        .transpose()
}
impl Panel {
    pub(super) fn grant_input(&mut self, start: bool, generation: u64) -> Result<()> {
        self.grant = None;
        let target = if start {
            let request = self.request()?;
            ensure!(
                self.review.as_ref() == Some(&request),
                "Review the selected microphone first"
            );
            ensure!(
                request.output.is_none(),
                "Disable headphone monitoring for API start"
            );
            let folder = directory(&request)?;
            Target::Start {
                request,
                gain: self.gain,
                folder,
            }
        } else {
            let c = &self
                .session
                .as_ref()
                .context("No active microphone")?
                .control;
            ensure!(
                c.running.load(Acquire) && !c.stop.load(Acquire) && !c.input_failed.load(Acquire),
                "Microphone unavailable"
            );
            Target::Stop {
                session: Arc::downgrade(c),
                recording: self.path.is_some(),
            }
        };
        self.grant = Some(Grant::new(generation, target));
        Ok(())
    }

    /// Kept separate from execution so stale targets can be exercised with
    /// synthetic sessions without ever enumerating or opening audio devices.
    fn authorize(
        &mut self,
        command: MicCommand,
        generation: u64,
        queued: Instant,
        now: Instant,
    ) -> Result<Action> {
        let grant = self
            .grant
            .take()
            .context("Approve the microphone action first")?;
        match grant.redeem(generation, queued, now)? {
            Target::Start {
                request,
                gain,
                folder,
            } => {
                command.validate(request.path.is_some(), false)?;
                ensure!(
                    self.request()? == request
                        && self.review.as_ref() == Some(&request)
                        && self.gain == gain
                        && directory(&request)? == folder,
                    "Microphone settings changed. Review again."
                );
                Ok(Action::Start)
            }
            Target::Stop { session, recording } => {
                command.validate(recording, true)?;
                let c = &self
                    .session
                    .as_ref()
                    .context("No active microphone")?
                    .control;
                ensure!(
                    session.ptr_eq(&Arc::downgrade(c))
                        && self.path.is_some() == recording
                        && c.running.load(Acquire)
                        && !c.stop.load(Acquire)
                        && !c.input_failed.load(Acquire),
                    "Microphone changed. Review again."
                );
                Ok(Action::Stop)
            }
        }
    }

    pub(crate) fn api_control(
        &mut self,
        command: MicCommand,
        generation: u64,
        queued: Instant,
        now: Instant,
    ) -> Result<()> {
        let action = self.authorize(command, generation, queued, now)?;
        self.act(action, false, true)
    }
}

#[cfg(test)]
mod tests {
    use super::{Action, MicCommand, Panel};
    use crate::microphone::device::{Endpoint, Session};
    use std::{
        sync::atomic::Ordering::Acquire,
        time::{Duration, Instant},
    };
    fn panel() -> Panel {
        let mut m = Panel::default();
        m.devices.inputs.push(Endpoint {
            name: "Synthetic".into(),
            index: 0,
        });
        m.devices.outputs.push(Endpoint {
            name: "Monitor".into(),
            index: 0,
        });
        m
    }
    fn after_review() -> Instant {
        Instant::now() + Duration::from_millis(10)
    }
    fn authorize(p: &mut Panel, command: MicCommand) -> anyhow::Result<Action> {
        let t = after_review();
        p.authorize(command, 3, t, t)
    }
    fn review(m: &mut Panel) {
        m.act(Action::Review, false, true).unwrap();
        m.grant_input(true, 3).unwrap();
    }

    #[test]
    fn opening_input_needs_separate_single_use_approval_and_identical_settings() {
        let mut m = panel();
        let input = MicCommand::Input(true);
        assert!(m.grant_input(true, 3).is_err());
        m.act(Action::Review, false, true).unwrap();
        assert!(authorize(&mut m, input).is_err());
        m.grant_input(true, 3).unwrap();
        assert!(matches!(authorize(&mut m, input), Ok(Action::Start)));
        assert!(authorize(&mut m, input).is_err());
        review(&mut m);
        m.gain = 125;
        assert!(authorize(&mut m, input).is_err());
        review(&mut m);
        m.devices.inputs[0].name = "Different".into();
        assert!(authorize(&mut m, input).is_err());
        review(&mut m);
        m.guard(false);
        assert!(authorize(&mut m, input).is_err());
        review(&mut m);
        m.act(Action::Revoke, false, true).unwrap();
        assert!(authorize(&mut m, input).is_err());
        m.headphones = Some(0);
        m.act(Action::Review, false, true).unwrap();
        assert!(m.grant_input(true, 3).is_err());
        assert!(m.session.is_none());
    }

    #[test]
    fn wav_approval_pins_destination_and_rechecks_for_collisions_before_device_access() {
        let mut m = panel();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("review.wav");
        m.path = Some(path.clone());
        let wav = MicCommand::Wav(Some(true));
        review(&mut m);
        assert!(authorize(&mut m, MicCommand::Input(true)).is_err());
        assert!(authorize(&mut m, wav).is_err());
        review(&mut m);
        assert!(matches!(authorize(&mut m, wav), Ok(Action::Start)));
        review(&mut m);
        assert!(matches!(
            authorize(&mut m, MicCommand::Wav(None)),
            Ok(Action::Start)
        ));
        assert!(!path.exists());
        review(&mut m);
        m.path = Some(dir.path().join("replaced.wav"));
        m.review = Some(m.request().unwrap());
        assert!(authorize(&mut m, wav).is_err());
        m.path = Some(path.clone());
        review(&mut m);
        std::fs::write(&path, b"existing").unwrap();
        assert!(authorize(&mut m, wav).is_err());
        assert_eq!(std::fs::read(path).unwrap(), b"existing");
        assert!(m.session.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn changing_the_reviewed_directory_link_invalidates_an_unused_recording_grant() {
        use std::os::unix::fs::symlink;
        let dir = tempfile::tempdir().unwrap();
        let link = dir.path().join("current");
        for sub in ["a", "b"] {
            std::fs::create_dir(dir.path().join(sub)).unwrap();
        }
        symlink("a", &link).unwrap();
        let mut m = panel();
        m.path = Some(link.join("take.wav"));
        review(&mut m);
        std::fs::remove_file(&link).unwrap();
        symlink("b", &link).unwrap();
        assert!(authorize(&mut m, MicCommand::Wav(None)).is_err());
        assert!(!link.join("take.wav").exists());
    }

    #[test]
    fn stop_requires_its_own_approval_bound_to_the_specific_live_capture() {
        for recording in [false, true] {
            let mut m = panel();
            let stop = if recording {
                MicCommand::Wav(Some(false))
            } else {
                MicCommand::Input(false)
            };
            assert!(m.grant_input(false, 3).is_err());
            m.session = Some(Session::synthetic());
            m.path = recording.then(|| "synthetic.wav".into());
            assert!(authorize(&mut m, stop).is_err());
            m.grant_input(false, 3).unwrap();
            m.session = Some(Session::synthetic());
            assert!(authorize(&mut m, stop).is_err());
            let control = m.session.as_ref().unwrap().control.clone();
            m.grant_input(false, 3).unwrap();
            let wrong = if recording {
                MicCommand::Input(false)
            } else {
                MicCommand::Wav(None)
            };
            assert!(authorize(&mut m, wrong).is_err());
            m.grant_input(false, 3).unwrap();
            let t = after_review();
            assert!(m.authorize(stop, 5, t, t).is_err());
            assert!(!control.stop.load(Acquire));
            m.grant_input(false, 3).unwrap();
            let t = after_review();
            m.api_control(stop, 3, t, t).unwrap();
            assert!(control.stop.load(Acquire));
            assert!(m.grant.is_none());
            assert!(m.grant_input(false, 3).is_err());
        }
    }
}

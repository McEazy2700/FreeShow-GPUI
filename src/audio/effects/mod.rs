//! Non-destructive per-cue processing. The decoder and renderer run off the
//! operator thread. No media starts and no cue changes until explicit action.
mod dsp;
mod render;
#[cfg(test)]
mod tests;
mod view;

use super::Desk;
use anyhow::{Context as _, Result, ensure};
use dsp::Settings;
use gpui::{Context, Window};
pub(super) use render::Applied;
use render::{Ready, Work};
use std::sync::Arc;

#[derive(Clone, Copy, Debug)]
pub(super) enum Knob {
    Gain,
    Band(usize),
    Threshold,
    Knee,
    Ratio,
    Attack,
    Release,
    Ceiling,
    Recovery,
}
impl Knob {
    fn read(self, s: Settings) -> (i16, i16, i16) {
        match self {
            Self::Gain => (s.gain as i16, -24, 24),
            Self::Band(i) => (s.bands[i] as i16, -24, 24),
            Self::Threshold => (s.threshold as i16, -60, 0),
            Self::Knee => (s.knee as i16, 0, 40),
            Self::Ratio => (s.ratio as i16, 1, 20),
            Self::Attack => (s.attack_ms as i16, 1, 500),
            Self::Release => (s.release_ms as i16, 1, 2000),
            Self::Ceiling => (s.ceiling as i16, -24, 0),
            Self::Recovery => (s.limiter_release_ms as i16, 1, 2000),
        }
    }
    fn change(self, s: &mut Settings, step: i16) {
        let (value, min, max) = self.read(*s);
        let next = value.saturating_add(step).clamp(min, max);
        match self {
            Self::Gain => s.gain = next as i8,
            Self::Band(i) => s.bands[i] = next as i8,
            Self::Threshold => s.threshold = next as i8,
            Self::Knee => s.knee = next as u8,
            Self::Ratio => s.ratio = next as u8,
            Self::Attack => s.attack_ms = next as u16,
            Self::Release => s.release_ms = next as u16,
            Self::Ceiling => s.ceiling = next as i8,
            Self::Recovery => s.limiter_release_ms = next as u16,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) enum Action {
    Open,
    Close,
    Reset,
    Compressor,
    Limiter,
    Adjust(Knob, i16),
    Render,
    Cancel,
    Apply,
    Bypass,
}

#[derive(Default)]
pub(super) struct Panel {
    settings: Settings,
    work: Option<Arc<Work>>,
    ready: Option<Ready>,
    message: String,
}
impl Panel {
    pub fn busy(&self) -> bool {
        self.work.is_some()
    }
    fn cancel(&mut self) {
        if let Some(work) = self.work.take() {
            work.cancel();
        }
    }
    fn finish(&mut self, job: &Arc<Work>, result: Result<Ready>) {
        if !self.work.as_ref().is_some_and(|w| Arc::ptr_eq(w, job)) {
            return;
        }
        self.work = None;
        match result {
            Err(e) => self.message = format!("Could not render • {e:#}"),
            Ok(ready) => self.ready = Some(ready),
        }
    }
}
impl Drop for Panel {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl Desk {
    pub(super) fn cue_effect_action(
        &mut self,
        action: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        use Action::*;
        let a = &mut self.audio;
        let index = a.selected.context("Select a cue")?;
        let cue = a.current().gpui_cues.get(index).context("Missing cue")?;
        let applied = cue.effects.clone();
        let start_ms = cue.start_ms;
        let source = a.current().songs[index].clone();
        let imported = a
            .current()
            .extra
            .get(super::interchange::REVIEWED)
            .and_then(serde_json::Value::as_bool)
            == Some(true);
        if matches!(action, Open) {
            let mut panel = Panel::default();
            if let Some(v) = applied {
                panel.settings = v.settings;
            }
            a.effects = Some(panel);
            return Ok(());
        }
        let panel = a.effects.as_mut().context("Open the cue effects first")?;
        ensure!(
            !panel.busy() || matches!(action, Cancel | Close),
            "Cancel the current render first"
        );
        match action {
            Open => unreachable!(),
            Close => a.effects = None,
            Cancel => {
                panel.cancel();
                panel.message = "Cancelled. Cue unchanged.".into();
            }
            Render => {
                ensure!(
                    !self.locked,
                    "Unlock the output before starting audio processing"
                );
                panel.settings.validate()?;
                panel.ready = None;
                panel.message.clear();
                let work = Arc::new(Work::default());
                let token = work.clone();
                panel.work = Some(work.clone());
                let settings = panel.settings;
                let home = crate::home();
                let job = cx.background_executor().spawn(async move {
                    if imported {
                        super::interchange::check_track(&source)?;
                    }
                    render::run(&home, &source, settings, &token)
                });
                cx.spawn_in(w, async move |this, cx| {
                    let result = job.await;
                    let _ = this.update_in(cx, |d, _, cx| {
                        if let Some(panel) = d.audio.effects.as_mut() {
                            panel.finish(&work, result);
                            cx.notify();
                        }
                    });
                })
                .detach();
            }
            Apply => {
                ensure!(!self.locked, "Output is locked");
                let ready = panel.ready.as_ref().context("Render this version first")?;
                ensure!(
                    ready.millis > start_ms,
                    "This cue starts beyond the processed audio"
                );
                ensure!(
                    ready.stats.clipped == 0,
                    "Adjust gain or enable the limiter before applying"
                );
                let active = ready.applied.clone();
                a.edit(move |list| {
                    list.gpui_cues[index].effects = Some(active);
                    Ok(())
                })?;
                if let Some(panel) = &mut a.effects {
                    if let Some(ready) = panel.ready.take() {
                        if let Err(err) = ready.keep() {
                            panel.message = format!(
                                "Applied. Could not clear the temporary file attribute. Check your backup • {err}"
                            );
                            return Ok(());
                        }
                    }
                    panel.message =
                        "Applied. Start the playlist again to hear this version.".into();
                }
            }
            Bypass => {
                ensure!(!self.locked, "Output is locked");
                a.edit(|list| {
                    let applied = list.gpui_cues[index]
                        .effects
                        .as_mut()
                        .context("No effects applied")?;
                    applied.bypass = !applied.bypass;
                    Ok(())
                })?;
                self.status = "Playback source updated for the next start".into();
            }
            Reset | Compressor | Limiter | Adjust(..) => {
                panel.ready = None;
                panel.message.clear();
                let s = &mut panel.settings;
                match action {
                    Reset => *s = Settings::default(),
                    Compressor => s.compressor = !s.compressor,
                    Limiter => s.limiter = !s.limiter,
                    Adjust(knob, step) => knob.change(s, step),
                    _ => unreachable!(),
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
impl Desk {
    pub(in crate::audio) fn exercise_cue_effects(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use super::Button;
        use Action::*;
        assert!(crate::operator::DATA.get().is_some());
        self.playlist_action(Button::Select(0), w, cx).unwrap();
        for action in [
            Open,
            Adjust(Knob::Band(1), -3),
            Compressor,
            Limiter,
            Render,
            Cancel,
        ] {
            self.playlist_action(Button::Fx(action), w, cx).unwrap();
        }
        assert!(!self.audio.effects.as_ref().unwrap().busy());
        let source = self.audio.current().songs[0].clone();
        let panel = self.audio.effects.as_mut().unwrap();
        let work = Arc::new(Work::default());
        panel.work = Some(work.clone());
        let result = render::run(&crate::home(), &source, panel.settings, &work).unwrap();
        panel.finish(&work, Ok(result));
        assert!(self.audio.current().gpui_cues[0].effects.is_none());
        self.handle(crate::Cmd::Lock, w, cx);
        assert!(self.cue_effect_action(Apply, w, cx).is_err());
        assert!(self.audio.current().gpui_cues[0].effects.is_none());
        self.handle(crate::Cmd::Lock, w, cx);
        self.cue_effect_action(Apply, w, cx).unwrap();
        self.cue_effect_action(Bypass, w, cx).unwrap();
        self.playlist_action(Button::Update, w, cx).unwrap();
        let saved = super::read().unwrap();
        let list = &saved[&self.audio.key];
        assert_eq!(list.songs[0], source);
        let active = list.gpui_cues[0].effects.as_ref().unwrap();
        assert!(active.bypass && active.settings.compressor && active.settings.limiter);
        assert_eq!(active.settings.bands[1], -3);
        assert!(active.path(&crate::home()).unwrap().is_file());
        assert!(list.gpui_cues[1].effects.is_none());
        assert!(!self.player.1.running());
    }
    pub(in crate::audio) fn write_effects_fixture(&self, path: &std::path::Path) {
        tests::source(path)
    }
}

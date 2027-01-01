//! Only an operator click can authorize recording. No path, window handle
//! or authorization is restored from a service document or preferences.
use super::*;
mod api;
pub(crate) use api::{ApiRequest, Grant, MicCommand};
use freeshow_media::broadcast::{
    Status,
    record::{self, Recording},
};
type Audience = WindowHandle<Output>;
#[derive(Clone, PartialEq)]
struct Review {
    mic: Option<microphone::mp4::Permission>,
    window: Audience,
    index: usize,
    title: String,
    path: PathBuf,
    fps: u32,
}
#[derive(Default)]
pub(super) struct Panel {
    index: usize,
    fps: Option<u32>,
    selecting: Option<Arc<()>>,
    mic: Option<microphone::mp4::Permission>,
    grant: Option<Grant<api::Target>>,
    serial: u64,
    review: Option<Review>,
    session: Option<(Review, Recording)>,
    message: String,
    state: Status,
}
impl Panel {
    fn rate(&self) -> u32 {
        self.fps.unwrap_or(25)
    }
    fn guard(&mut self, allowed: bool) {
        if !allowed {
            self.grant = None;
            self.mic = None;
            self.review = None;
            self.selecting = None;
        }
    }
    pub fn close(&mut self) -> Result<()> {
        self.guard(false);
        if let Some((_, recording)) = self.session.take() {
            recording.close()?;
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug)]
enum Action {
    Allow(bool),
    Revoke,
    Choose(usize),
    Microphone,
    Rate(u32),
    Destination,
    Confirm,
    Cancel,
    Stop,
}
fn control(
    cx: &Context<Desk>,
    label: impl crate::locale::ButtonLabel,
    action: Action,
) -> Stateful<Div> {
    let label = label.localized();
    row()
        .id(SharedString::from(format!("record-{action:?}")))
        .cursor_pointer()
        .h(px(32.))
        .px_2()
        .flex_none()
        .rounded_sm()
        .bg(theme::chrome(
            if matches!(action, Action::Stop | Action::Confirm) {
                0x992d45
            } else {
                0x333a4b
            },
        ))
        .hover(|s| s.bg(theme::hover(false)))
        .child(label)
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            if let Err(err) = d.record_action(action, cx) {
                d.recording.guard(false);
                d.recording.message = err.to_string();
            }
            cx.notify();
        }))
}
#[cfg(windows)]
fn start(request: &Review, cx: &mut Context<Desk>) -> Result<Recording> {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    request.window.update(cx, |output, w, _| {
        ensure!(!output.stage, "Stage output is private");
        let handle = HasWindowHandle::window_handle(&*w)
            .map_err(|_| anyhow::anyhow!("Output unavailable"))?;
        let RawWindowHandle::Win32(native) = handle.as_raw() else {
            anyhow::bail!("Windows audience output required")
        };
        let audio = request.mic.as_ref().map(|m| m.attach()).transpose()?;
        Recording::start_with_audio(native.hwnd.get(), request.path.clone(), request.fps, audio)
    })?
}
#[cfg(not(windows))]
fn start(_: &Review, _: &mut Context<Desk>) -> Result<Recording> {
    anyhow::bail!("MP4 recording requires Windows")
}

impl Desk {
    pub(crate) fn record_target(&self, index: usize, cx: &App) -> Option<Audience> {
        self.outputs
            .get(index)
            .copied()
            .flatten()
            .filter(|h| h.read(cx).is_ok_and(|o| !o.stage))
    }
    pub(super) fn record_guard(&mut self) {
        self.recording.guard(!self.locked && self.page == "Record");
    }
    pub(super) fn tick_recording(&mut self, cx: &mut Context<Self>) {
        if self.recording.grant.as_ref().is_some_and(|g| {
            self.page != "Record" || !g.current(self.recording_generation(), Instant::now())
        }) {
            self.recording.grant = None;
            cx.notify();
        }
        let Some((live, _)) = &self.recording.session else {
            return;
        };
        let current = self.record_target(live.index, cx);
        let p = &mut self.recording;
        let Some((live, session)) = &mut p.session else {
            return;
        };
        if current != Some(live.window) && !session.stopping() {
            p.grant = None;
            session.stop();
            cx.notify();
        }
        if let Some(result) = session.finished() {
            p.message = match result {
                Ok(saved) => format!(
                    "{} frames saved to {}{}",
                    saved.frames,
                    saved.path.display(),
                    saved
                        .interrupted
                        .map(|e| format!(" • Stopped early • {e}"))
                        .unwrap_or_default()
                ),
                Err(e) => format!("Recording stopped • {e:#}"),
            };
            self.status = p.message.clone();
            p.grant = None;
            p.session = None;
            cx.notify();
        } else {
            let next = session.status();
            if next.sent / live.fps as u64 != p.state.sent / live.fps as u64
                || (p.state.sent == 0 && next.sent != 0)
            {
                cx.notify();
            }
            p.state = next;
        }
    }
    fn record_action(&mut self, action: Action, cx: &mut Context<Self>) -> Result<()> {
        self.recording.grant = None;
        match action {
            Action::Allow(start) => return self.grant_output(start, cx),
            Action::Revoke => return Ok(()),
            _ => {}
        }
        if let Action::Stop = action {
            if let Some((_, session)) = &mut self.recording.session {
                session.stop();
            }
            return Ok(());
        }
        ensure!(
            self.page == "Record" && !self.locked,
            "Unlock output before recording"
        );
        let p = &mut self.recording;
        ensure!(p.session.is_none(), "Stop the active recording first");
        p.message.clear();
        p.selecting = None;
        if !matches!(action, Action::Confirm) {
            p.review = None;
        }
        match action {
            Action::Cancel => {
                p.mic = None;
                return Ok(());
            }
            Action::Microphone => {
                if p.mic.take().is_none() {
                    p.mic = Some(self.microphone.mp4_input().ok_or_else(|| {
                        anyhow::anyhow!(
                            "Start an unmuted 44.1 or 48 kHz microphone session in Live first"
                        )
                    })?);
                }
                return Ok(());
            }
            Action::Rate(fps) => {
                p.fps = Some(fps);
                return Ok(());
            }
            Action::Choose(id) => {
                p.index = id;
                return Ok(());
            }
            _ => {}
        }
        let index = p.index;
        let fps = p.rate();
        let mic = p.mic.clone();
        let window = self
            .record_target(index, cx)
            .ok_or_else(|| anyhow::anyhow!("Open the selected audience output first"))?;
        let title = self.displays.title(index);
        if matches!(action, Action::Confirm) {
            let request = self
                .recording
                .review
                .take()
                .ok_or_else(|| anyhow::anyhow!("Choose a recording file first"))?;
            ensure!(
                request.window == window
                    && request.index == index
                    && request.fps == fps
                    && request.title == title,
                "Output changed. Review again."
            );
            self.recording.mic = None;
            ensure!(
                request.mic == mic && (mic.is_none() || mic == self.microphone.mp4_input()),
                "Microphone changed. Review again."
            );
            let encoder = start(&request, cx)?;
            self.recording.state = Status::default();
            self.recording.serial = self.recording.serial.wrapping_add(1);
            self.recording.session = Some((request, encoder));
            return Ok(());
        }
        let id = Arc::new(());
        self.recording.selecting = Some(id.clone());
        let name = chrono::Local::now()
            .format("FreeShow-%Y%m%d-%H%M%S.mp4")
            .to_string();
        let result = cx.prompt_for_new_path(
            &dirs::video_dir()
                .or_else(dirs::document_dir)
                .unwrap_or_else(home),
            Some(&name),
        );
        cx.spawn(async move |this, cx| {
            let result = result.await;
            let _ = this.update(cx, |d, cx| {
                if !d
                    .recording
                    .selecting
                    .as_ref()
                    .is_some_and(|pending| Arc::ptr_eq(pending, &id))
                {
                    return;
                }
                d.recording.selecting = None;
                if !d.locked && d.page == "Record" && d.record_target(index, cx) == Some(window) {
                    match result {
                        Ok(Ok(Some(mut path))) => {
                            if path.extension().is_none() {
                                path.set_extension("mp4");
                            }
                            match record::check(&path, fps) {
                                Ok(()) => {
                                    d.recording.review = Some(Review {
                                        mic,
                                        index,
                                        title,
                                        window,
                                        path,
                                        fps,
                                    })
                                }
                                Err(e) => d.recording.message = e.to_string(),
                            }
                        }
                        Ok(Err(e)) => d.recording.message = e.to_string(),
                        _ => {}
                    }
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
    pub(super) fn recording_badge(&self, head: Div, cx: &Context<Self>) -> Div {
        let Some((_, session)) = &self.recording.session else {
            return head;
        };
        head.child(
            control(
                cx,
                if session.stopping() {
                    "Saving MP4…"
                } else if let Some((review, _)) = &self.recording.session
                    && let Some(source) = &review.mic
                {
                    if source.active() {
                        "REC + Mic • Stop"
                    } else {
                        "REC • Mic lost • Stop"
                    }
                } else {
                    "REC • Stop"
                },
                Action::Stop,
            )
            .h_full(),
        )
    }
    pub(super) fn recording_panel(&self, main: Div, cx: &Context<Self>) -> Div {
        let p = &self.recording;
        let mut body=col().id("record-output").p_4().size_full().gap_3().overflow_y_scroll().text_sm()
            .child(row().gap_2().child(ui::button(cx,"back","Settings",Page("Settings"))).child(div().font_weight(FontWeight::BOLD).child("Record audience video")))
            .child("Windows • H.264 MP4 • Excludes stage notes, operator controls and system playback audio.");
        if !p.message.is_empty() {
            body = body.child(div().text_color(rgb(0xffcf88)).child(p.message.clone()));
        }
        if let Some((live, session)) = &p.session {
            let s = p.state;
            return main.child(
                body.child(format!(
                    "{} • {} × {} • {} fps",
                    live.title, s.size[0], s.size[1], live.fps
                ))
                .child(live.path.display().to_string())
                .when(!session.stopping(), |d| {
                    d.child(self.output_permissions(false, cx))
                })
                .child(match &live.mic {
                    Some(source) if source.active() => source.label(),
                    Some(_) => {
                        "Microphone stopped. The audio track will continue with silence.".into()
                    }
                    None => "Video only".into(),
                })
                .child(format!(
                    "{} frames recorded • {} intervals missed",
                    s.sent, s.skipped
                ))
                .child(
                    row()
                        .gap_2()
                        .child(control(
                            cx,
                            if session.stopping() {
                                "Saving…"
                            } else {
                                "Stop and save"
                            },
                            Action::Stop,
                        ))
                        .child(ui::button(cx, "back", "Show", Page("Show"))),
                ),
            );
        }
        if let Some(r) = &p.review {
            return main.child(body.child(format!("Record {} at {} fps?",r.title,r.fps))
                .child(r.path.display().to_string())
                .child(r.mic.as_ref().map_or_else(||"Video only".to_string(),|m|format!("Record audio from this active input? {}. Mute and pause insert silence.",m.label())))
                .child("The recording includes future slides, cameras and shared screens visible on this output. Make sure everyone involved has agreed. Recording continues when you leave this page.")
                .child(row().gap_2().child(control(cx,"Cancel",Action::Cancel)).child(control(cx,"Start recording",Action::Confirm)))
                .child(self.output_permissions(true,cx)));
        }
        let mut choices = row().flex_wrap().gap_2();
        for i in 0..self.outputs.len() {
            if self.record_target(i, cx).is_some() {
                choices = choices.child(
                    control(cx, self.displays.title(i), Action::Choose(i))
                        .when(p.index == i, |v| v.bg(rgb(0x8d3262))),
                );
            }
        }
        if self.outputs[0].is_none() {
            choices = choices.child(ui::button(
                cx,
                "play",
                "Open audience output",
                ToggleOutput(false),
            ));
        }
        let rate = row().gap_2().children([15, 25, 30].map(|fps| {
            control(cx, format!("{fps} fps"), Action::Rate(fps))
                .when(fps == p.rate(), |v| v.bg(rgb(0x8d3262)))
        }));
        main.child(body.child("Choose one visible audience window. Resizing, minimizing or closing it ends recording. Stop NDI sharing on this window first.")
            .child(choices).child(rate)
            .child(row().gap_2()
                .child(control(cx,if p.mic.is_some(){"Remove microphone"}else{"Include microphone"},Action::Microphone))
                .child(p.mic.as_ref().map_or_else(||"Video only • Start an input in Live → Microphone to include sound.".to_string(),|m|m.label())))
            .child("Select a new local file. Allow enough disk space for the entire recording. Maximum duration is 12 hours.")
            .child(row().child(control(cx,"Choose MP4 file…",Action::Destination))))
    }
}

#[cfg(test)]
impl Desk {
    pub(crate) fn exercise_record_picker(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let audience = self.record_target(0, cx).expect("visible audience");
        assert!(self.outputs[1].is_some());
        assert!(self.record_target(1, cx).is_none(), "stage privacy");
        self.handle(Cmd::Page("Record"), w, cx);
        assert!(self.record_action(Action::Microphone, cx).is_err());
        assert!(self.recording.mic.is_none());
        self.record_action(Action::Choose(0), cx).unwrap();
        self.record_action(Action::Rate(25), cx).unwrap();
        let mut request = Review {
            mic: None,
            window: audience,
            index: 0,
            title: self.displays.title(0),
            path: home().join("never-record.mp4"),
            fps: 15,
        };
        self.recording.review = Some(request.clone());
        assert!(
            self.record_action(Action::Confirm, cx).is_err(),
            "stale frame rate"
        );
        assert!(self.recording.review.is_none());
        request.fps = 25;
        self.recording.review = Some(request.clone());
        self.exercise_record_consent(cx);
        assert!(self.recording.review.is_none());
        self.recording.review = Some(request);
        self.recording.selecting = Some(Arc::new(()));
        self.handle(Cmd::Page("Show"), w, cx);
        assert!(self.recording.review.is_none() && self.recording.selecting.is_none());
        assert!(self.recording.session.is_none());
        assert!(!home().join("never-record.mp4").exists());
    }
}

// Run only inside operator_windows with its generated rehearsal show. Compare
// independent PrintWindow and WGC/MP4 decodes, including non-client cropping.
#[cfg(all(windows, test))]
#[derive(Default)]
pub(crate) enum Probe {
    #[default]
    Start,
    Capturing,
    Playing(freeshow_media::Player),
}
#[cfg(all(windows, test))]
impl Probe {
    pub(crate) fn advance(&mut self, d: &mut Desk, w: &mut Window, cx: &mut Context<Desk>) -> bool {
        assert_eq!(crate::operator::DATA.get(), Some(&home()));
        let path = home().join("test audience.mp4");
        match self {
            Self::Start => {
                assert_eq!(d.screen.current.as_ref().unwrap().text, "Original");
                d.handle(Cmd::Page("Record"), w, cx);
                d.record_action(Action::Choose(0), cx).unwrap();
                d.record_action(Action::Rate(15), cx).unwrap();
                d.recording.review = Some(Review {
                    mic: None,
                    window: d.record_target(0, cx).unwrap(),
                    index: 0,
                    title: d.displays.title(0),
                    path,
                    fps: 15,
                });
                d.record_action(Action::Confirm, cx).unwrap();
                d.handle(Cmd::Page("Show"), w, cx);
                *self = Self::Capturing;
            }
            Self::Capturing => {
                if let Some((_, recording)) = &d.recording.session {
                    if !recording.stopping() && recording.status().sent >= 15 {
                        d.record_action(Action::Stop, cx).unwrap();
                    }
                } else {
                    assert!(
                        path.is_file() && !d.recording.message.contains("Stopped early"),
                        "{}",
                        d.recording.message
                    );
                    *self = Self::Playing(freeshow_media::Player::open(&path, true).unwrap());
                }
            }
            Self::Playing(player) => {
                let Some(frame) = player.poll().unwrap() else {
                    return false;
                };
                let original = image::open("windows-audience.png").unwrap().to_luma8();
                assert_eq!(original.dimensions(), (frame.width, frame.height));
                let decoded = image::GrayImage::from_fn(frame.width, frame.height, |x, y| {
                    // The synthetic audience consists only of white text on black.
                    image::Luma([frame.bgra[((y * frame.width + x) * 4 + 1) as usize]])
                });
                let mut bright = 0;
                let mut changed = 0;
                for (&a, &b) in original.as_raw().iter().zip(decoded.as_raw()) {
                    bright += usize::from(a >= 128);
                    changed += usize::from((a >= 128) != (b >= 128));
                }
                assert!(
                    bright > 60 && changed * 10 < bright,
                    "Recording changed {changed} foreground pixels with {bright} in the audience"
                );
                decoded.save("windows-recording.png").unwrap();
                println!(
                    "FREESHOW_AUDIENCE_MP4=PASS {bright} bright pixels, {changed} differences"
                );
                *self = Self::Start;
                return true;
            }
        }
        false
    }
}

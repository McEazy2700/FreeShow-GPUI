//! Private, silent video cueing. The worker itself moves to program on Take.
//! No marker or media file can start a preview without an operator action.
use super::*;
use crate::ui::button;
use anyhow::Context as _;
use freeshow_media::Control;
use sha2::{Digest, Sha256};
use std::path::Path;

#[derive(Clone, Debug)]
pub(super) enum Action {
    Load(usize),
    Pause(bool),
    Seek(u64),
    Mark,
    Remove(u64),
    Take,
    Close,
}

#[derive(Default)]
pub(super) struct Preview {
    session: Option<Session>,
    presented: video::Presented,
}
struct Session {
    path: PathBuf,
    decoder: video::Decoder,
    frame: Option<Arc<RenderImage>>,
    marks: Vec<u64>,
    // After a seek the old picture is no longer eligible for Take.
    waiting: Option<Instant>,
}

fn key(path: &Path) -> PathBuf {
    let id = Sha256::digest(path.as_os_str().as_encoded_bytes());
    home().join("markers").join(format!("{id:x}.json"))
}

fn read_marks(path: &Path) -> Result<Vec<u64>> {
    if !path.try_exists()? {
        return Ok(vec![]);
    }
    ensure!(path.metadata()?.len() <= 8192, "Marker file too large");
    let values: Vec<u64> = serde_json::from_slice(&std::fs::read(path)?)?;
    ensure!(
        values.len() <= 256 && values.windows(2).all(|a| a[0] < a[1]),
        "Invalid video markers"
    );
    Ok(values)
}
fn mark(path: &Path, marks: &mut Vec<u64>, at: u64, remove: bool) -> Result<()> {
    let mut next = marks.clone();
    match (next.binary_search(&at), remove) {
        (Ok(i), true) => {
            next.remove(i);
        }
        (Err(i), false) => {
            ensure!(next.len() < 256, "Limit of 256 markers per video");
            next.insert(i, at);
        }
        _ => return Ok(()),
    }
    save(path, &serde_json::to_vec(&next)?)?;
    *marks = next;
    Ok(())
}
fn clock(ms: u64) -> String {
    format!("{}:{:02}.{:01}", ms / 60000, ms / 1000 % 60, ms / 100 % 10)
}

impl Preview {
    pub(super) fn active(&self) -> bool {
        self.session.is_some()
    }
    pub(super) fn retire(&mut self, w: &Window) {
        self.presented
            .update(self.session.as_ref().map(|s| &s.frame).unwrap_or(&None), w);
    }
    pub(super) fn close(&mut self) {
        self.session = None;
    }
    fn poll(&mut self) -> Result<bool> {
        let Some(s) = &mut self.session else {
            return Ok(false);
        };
        if let Some(frame) = s.decoder.poll()? {
            s.frame = Some(frame);
            s.waiting = None;
            return Ok(true);
        }
        ensure!(
            s.waiting
                .is_none_or(|i| i.elapsed() < Duration::from_secs(10)),
            "No preview frame after seek"
        );
        Ok(false)
    }
}

impl Desk {
    pub(super) fn tick_preview(&mut self, cx: &mut Context<Self>) {
        match self.preview.poll() {
            Ok(false) => {}
            Ok(true) => cx.notify(),
            Err(e) => {
                self.preview.close();
                self.status = format!("Video preview • {e}");
                cx.notify();
            }
        }
    }
    pub(super) fn preview_action(&mut self, a: Action, cx: &mut Context<Self>) -> Result<()> {
        use self::Action::{Close, Load, Mark, Pause, Remove, Seek, Take};
        ensure!(self.drawer == "Player", "Open Player to cue a video");
        match a {
            Close => {
                self.preview.close();
                return Ok(());
            }
            Load(i) => {
                let path = self
                    .project()
                    .media
                    .get(i)
                    .context("Choose a video")?
                    .clone();
                let marks = read_marks(&key(&path))?;
                let decoder = video::Decoder::start(&path, self.routing.video()?)?;
                self.preview.session = Some(Session {
                    path,
                    decoder,
                    frame: None,
                    marks,
                    waiting: None,
                });
                return Ok(());
            }
            _ => {}
        }
        let s = self
            .preview
            .session
            .as_mut()
            .context("Preview a clip first")?;
        let player = &s.decoder.0;
        let status = player.status();
        ensure!(status.muted, "Private preview must be silent");
        match a {
            Pause(p) => player.control(Control::Pause(p))?,
            Seek(ms) => {
                ensure!(ms < status.duration_ms, "Cue must be before the end");
                player.control(Control::Seek(ms))?;
                s.frame = None;
                s.waiting = Some(Instant::now());
            }
            Mark => {
                ensure!(
                    s.frame.is_some() && status.position_ms < status.duration_ms,
                    "Wait for video"
                );
                mark(&key(&s.path), &mut s.marks, status.position_ms, false)?;
            }
            Remove(ms) => mark(&key(&s.path), &mut s.marks, ms, true)?,
            Take => {
                ensure!(!self.locked, "Unlock output first");
                ensure!(s.frame.is_some(), "Wait for a preview frame");
                let session = self.preview.session.take().unwrap();
                self.macros.interrupt();
                self.cancel_timeline(cx);
                self.stop_motion(cx);
                self.advance_on_end = false;
                self.wait_for_video = false;
                self.decoder = Some(session.decoder);
                self.screen.hide_bg = false;
                self.screen.motion = session.frame;
                // The preview texture is now tracked by the program renderer.
                self.preview.presented = Default::default();
            }
            Close | Load(_) => unreachable!(),
        }
        Ok(())
    }

    pub(super) fn player_tray(&self, cx: &Context<Self>) -> (Div, Div) {
        use self::Action::{Close, Load, Mark, Pause, Remove, Seek, Take};
        let btn = |i: &str, label: &str, a| button(cx, i, label.to_string(), CueVideo(a)).px_1();
        let mut head = row()
            .gap_2()
            .child(button(cx, "import", "Add video", Open("Media")));
        let mut body = row().gap_2().items_start().w_full();
        if let Some(s) = &self.preview.session {
            let status = s.decoder.0.status();
            let t = status.position_ms;
            let total = status.duration_ms;
            head = head
                .child("Preview • muted")
                .child(btn(
                    if status.paused { "play" } else { "pause" },
                    "",
                    Pause(!status.paused),
                ))
                .child(btn("previousFull", "", Seek(0)))
                .child(btn("", "−1s", Seek(t.saturating_sub(1000))))
                .child(format!("{} / {}", clock(t), clock(total)))
                .child(btn(
                    "",
                    "+1s",
                    Seek(t.saturating_add(1000).min(total.saturating_sub(100))),
                ))
                .child(btn("add", "Marker", Mark))
                .child(btn("display", "Take live", Take).bg(theme::chrome(0x9c2542)))
                .child(btn("close", "Cancel", Close));
            body = body
                .child(
                    div()
                        .w(px(164.))
                        .h(px(92.))
                        .bg(rgb(0))
                        .flex_none()
                        .when_some(s.frame.clone(), |d, f| {
                            d.child(img(f).size_full().object_fit(ObjectFit::Contain))
                        }),
                )
                .child(
                    col()
                        .w(px(176.))
                        .flex_none()
                        .gap_1()
                        .child(
                            div().truncate().child(
                                s.path
                                    .file_name()
                                    .unwrap_or_default()
                                    .to_string_lossy()
                                    .to_string(),
                            ),
                        )
                        .children(s.marks.iter().map(|&ms| {
                            row().child(btn("play", &clock(ms), Seek(ms))).child(btn(
                                "delete",
                                "",
                                Remove(ms),
                            ))
                        })),
                );
        } else if let Some(d) = &self.decoder {
            head = head
                .child("Live")
                .child(self.transport(true, d.0.status(), cx))
                .child(button(cx, "stop", "Stop", Motion(None)));
        } else {
            head = head.child("Select a local clip to preview privately. Take live starts muted.");
        }
        let clips = self
            .project()
            .media
            .iter()
            .enumerate()
            .filter(|(_, p)| video::video(p));
        let mut items = row().flex_1().min_w_0().flex_wrap().gap_1();
        for (i, p) in clips {
            items = items.child(
                btn(
                    "video",
                    &p.file_name().unwrap_or_default().to_string_lossy(),
                    Load(i),
                )
                .w(px(190.))
                .justify_start()
                .bg(theme::chrome(0x191923)),
            );
        }
        (head, body.child(items))
    }
}

#[cfg(test)]
mod tests {
    use super::{clock, key, mark, read_marks};
    #[test]
    fn marks_are_local_sorted_and_transactional() {
        let temp = tempfile::tempdir().unwrap();
        let file = temp.path().join("path/cues.json");
        let mut marks = Vec::new();
        for t in [1001, 20, 900, 20, 11] {
            mark(&file, &mut marks, t, false).unwrap();
        }
        assert_eq!(read_marks(&file).unwrap(), [11, 20, 900, 1001]);
        mark(&file, &mut marks, 20, true).unwrap();
        assert!(mark(temp.path(), &mut marks, 21, false).is_err());
        assert_eq!(marks, [11, 900, 1001]);
        assert_ne!(key(&file), key(&temp.path().join("cues.json")));
        assert_eq!(clock(6_101_998), "101:41.9");
        std::fs::write(&file, b"[1,1]").unwrap();
        assert!(read_marks(&file).is_err());
    }
}

#[cfg(test)]
impl Desk {
    pub(super) fn preview_ready(&self, step: usize) -> bool {
        let Some(s) = &self.preview.session else {
            panic!("Preview lost: {}", self.status)
        };
        let st = s.decoder.0.status();
        s.frame.is_some() && st.duration_ms > 1000 && (step == 122 || st.paused)
    }
    pub(super) fn exercise_preview(&mut self, step: usize, w: &mut Window, cx: &mut Context<Self>) {
        use self::Action::{Load, Mark, Pause, Seek, Take};
        let cmd = |d: &mut Desk, a, w: &mut Window, cx: &mut Context<Desk>| {
            d.handle(CueVideo(a), w, cx);
        };
        match step {
            121 => {
                self.handle(Clear("All"), w, cx);
                self.handle(Drawer("Player"), w, cx);
                let i = self.selection.project.media.len();
                self.selection.project.media.push(
                    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("tests/fixtures/motion.mp4"),
                );
                cmd(self, Load(i), w, cx);
                assert!(self.preview.active(), "{}", self.status);
            }
            122 => cmd(self, Pause(true), w, cx),
            123 => {
                cmd(self, Seek(500), w, cx);
                assert!(self.preview.session.as_ref().unwrap().frame.is_none());
            }
            124 => {
                cmd(self, Mark, w, cx);
                let session = self.preview.session.as_ref().unwrap();
                assert_eq!(session.marks.len(), 1, "{}", self.status);
                assert!(session.marks[0].abs_diff(500) < 180, "{:?}", session.marks);
                self.handle(Lock, w, cx);
                cmd(self, Take, w, cx);
                assert!(
                    self.preview.active() && self.decoder.is_none() && self.screen.motion.is_none()
                );
                self.handle(Lock, w, cx);
            }
            125 => {
                let frame = self
                    .preview
                    .session
                    .as_ref()
                    .unwrap()
                    .frame
                    .clone()
                    .unwrap();
                cmd(self, Take, w, cx);
                assert!(Arc::ptr_eq(self.screen.motion.as_ref().unwrap(), &frame));
                let status = self.decoder.as_ref().unwrap().0.status();
                assert!(status.muted && status.paused);
                assert!(!self.preview.active());
            }
            126 => {
                self.handle(Motion(None), w, cx);
                self.handle(Drawer("Live"), w, cx);
                assert!(!self.live.running());
            }
            _ => unreachable!(),
        }
    }
}

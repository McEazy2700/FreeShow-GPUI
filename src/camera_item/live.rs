//! Nested under live to share the camera's consent and frame lifecycle.
use super::*;

impl Live {
    pub(super) fn local_camera(&self) -> bool {
        #[cfg(test)]
        let source = self.camera.is_some() || self.test_pattern;
        #[cfg(not(test))]
        let source = self.camera.is_some();
        self.kind == Kind::Camera && !self.ndi.visible() && source
    }
}

impl Desk {
    /// Permission belongs to a single audience slide. Cancel a queued take
    /// too, without interrupting any unrelated background still playing.
    pub(crate) fn stop_boxes(&mut self) {
        if self.live.boxes {
            self.live.stop();
            self.screen.camera_item = None;
        }
    }

    pub(crate) fn guard_boxes(&mut self) {
        if self.live.boxes
            && self.live.mode == Mode::Pending
            && (self.locked || self.page != "Camera")
        {
            self.stop_boxes();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Button, Kind, Live, Mode, PixelsFrame};
    use crate::camera_item::Action;
    #[cfg(target_os = "linux")]
    use crate::{Arc, Duration, Show, Timer, json};
    use crate::{Cmd::*, Desk};

    use gpui::{Context, Window};

    fn pixels(value: [u8; 4]) -> PixelsFrame {
        PixelsFrame {
            width: 16,
            height: 8,
            bgra: value.repeat(128),
        }
    }

    #[test]
    fn boxes_are_local_camera_only() {
        let mut live = Live::default();
        assert!(!live.local_camera());
        live.test_pattern = true;
        assert!(live.local_camera());
        for kind in [Kind::Window, Kind::Monitor] {
            live.kind = kind;
            assert!(!live.local_camera());
        }
        live.stop();
        assert!(!live.boxes && !live.test_pattern);
    }

    impl Desk {
        fn fake_preview(&mut self) {
            assert_eq!(self.live.mode, Mode::Idle);
            assert!(self.live.camera.is_none());
            self.live.kind = Kind::Camera;
            self.live.mode = Mode::Preview;
            self.live.test_pattern = true;
            assert!(!self.camera_frame(pixels([0, 0, 255, 255])).unwrap());
            assert!(self.screen.program_frame().is_none());
        }

        pub(crate) fn exercise_camera_item(
            &mut self,
            step: usize,
            w: &mut Window,
            cx: &mut Context<Self>,
        ) {
            match step {
                0 => {
                    if self.locked {
                        self.handle(Lock, w, cx);
                    }
                    self.handle(Clear("All"), w, cx);
                    self.handle(New, w, cx);
                    self.handle(Page("Edit"), w, cx);
                    self.handle(CameraBox(Action::Add), w, cx);
                    let layer = self.cue().layers.last().unwrap();
                    assert!(layer.camera.is_some(), "{}", self.status);
                    self.handle(CameraBox(Action::Place(layer.item, "Lower left")), w, cx);
                    assert_eq!(
                        self.cue().layers.last().unwrap().bounds,
                        [64., 656., 640., 360.]
                    );
                    self.handle(Undo(false), w, cx);
                    assert_eq!(
                        self.cue().layers.last().unwrap().bounds,
                        [1216., 64., 640., 360.]
                    );
                }
                1 => {
                    self.handle(Page("Show"), w, cx);
                    self.handle(Take(self.selection.cue), w, cx);
                    assert!(self.screen.camera_count() > 0, "{}", self.status);
                    self.handle(Page("Camera"), w, cx);
                    self.fake_preview();
                    self.camera_command(Button::TakeBoxes).unwrap();
                    self.handle(Lock, w, cx);
                    assert!(!self.live.running() && self.screen.camera_item.is_none());
                    self.handle(Lock, w, cx);
                    self.fake_preview();
                    self.camera_command(Button::TakeBoxes).unwrap();
                    assert!(self.screen.program_frame().is_none());
                    assert!(self.camera_frame(pixels([0, 250, 0, 255])).unwrap());
                    self.display_video(cx);
                    assert!(self.screen.motion.is_none());
                    assert_eq!(
                        self.screen
                            .camera_item
                            .as_ref()
                            .unwrap()
                            .as_bytes(0)
                            .unwrap()[1],
                        250
                    );
                    assert!(self.scene_for(1).camera_item.is_none());
                }
                2 => {
                    self.handle(Lock, w, cx);
                    self.camera_command(Button::Emergency).unwrap();
                    assert!(self.screen.program_frame().is_none());
                    self.handle(Lock, w, cx);
                    self.fake_preview();
                    self.camera_command(Button::TakeBoxes).unwrap();
                    assert!(self.camera_frame(pixels([1, 2, 3, 255])).unwrap());
                    self.handle(Page("Show"), w, cx);
                    self.handle(Take(self.selection.cue), w, cx);
                    assert!(!self.live.running() && self.screen.camera_item.is_none());
                }
                _ => unreachable!(),
            }
        }
    }

    // Invoked in a dedicated process by scripts/camera_item.py. No test
    // pattern, device switches or file triggers exist in production builds.
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "isolated Xvfb process required"]
    fn camera_pixels() {
        use std::sync::atomic::{AtomicBool, Ordering};
        assert_eq!(
            std::env::var("FREESHOW_TEST_DISPLAY").unwrap(),
            std::env::var("DISPLAY").unwrap()
        );
        let dir = tempfile::tempdir().unwrap();
        crate::operator::DATA.set(dir.path().into()).unwrap();
        let path = dir.path().join("Camera.show");
        let mut show = Show::new("Camera routing", &[("Camera", "")]);
        let id = show.cues[0].id.clone();
        let slide = &mut show.data["slides"][&id];
        slide["settings"] = json!({"color":"#111722"});
        let item = |x, y| {
            json!({"type":"media","mediaType":"input","device":{"type":"camera","id":"must-never-open"},
           "fit":"contain","style":format!("left:{x}px;top:{y}px;width:800px;height:400px;background-color:#243046;")})
        };
        let mut legacy = item(1060, 90);
        legacy["type"] = json!("camera");
        legacy["cropping"] = json!({"type":"ppt","left":50});
        let mut clip = item(60, 590);
        clip["cropping"] = json!({"type":"clip","left":"25","right":25});
        let mut other = item(1060, 590);
        other["device"]["type"] = json!("screen");
        slide["items"] = json!([item(60, 90), legacy, clip, other]);
        crate::save(&path, &show.export().unwrap()).unwrap();
        let passed = Arc::new(AtomicBool::new(false));
        let done = passed.clone();
        crate::launch(vec![path], move |desk, window, cx| {
            let handle = window.window_handle();
            cx.spawn(async move |cx| {
                for step in 0..4 {
                    Timer::after(Duration::from_millis(if step == 0 { 650 } else { 3800 })).await;
                    handle
                        .update(cx, |_, w, cx| {
                            desk.update(cx, |d, cx| match step {
                                0 => {
                                    d.handle(Take(0), w, cx);
                                    assert_eq!(d.screen.camera_count(), 3);
                                    d.handle(ToggleOutput(false), w, cx);
                                    d.handle(Page("Camera"), w, cx);
                                    d.fake_preview();
                                    d.sync(cx);
                                }
                                1 => {
                                    d.camera_command(Button::TakeBoxes).unwrap();
                                    let mut bars = pixels([42, 204, 50, 255]);
                                    for row in bars.bgra.chunks_exact_mut(64) {
                                        row[32..].copy_from_slice(&[244, 130, 33, 255].repeat(8));
                                    }
                                    assert!(d.camera_frame(bars).unwrap());
                                    d.display_video(cx);
                                    cx.notify();
                                }
                                2 => {
                                    d.handle(Clear("Media"), w, cx);
                                    assert!(
                                        !d.live.running() && d.screen.program_frame().is_none()
                                    );
                                }
                                _ => {
                                    done.store(true, Ordering::Release);
                                    d.handle(Quit, w, cx);
                                }
                            })
                        })
                        .unwrap();
                }
            })
            .detach();
        });
        assert!(passed.load(Ordering::Acquire));
    }
}

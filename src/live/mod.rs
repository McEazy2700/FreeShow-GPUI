//! Camera preview and the presentation use distinct render images. A manual
//! take switches at a fresh frame boundary so an old preview is never aired.
//! Capture state belongs to the operator window. Nothing is persisted.
use super::*;
use freeshow_media::{
    Frame as PixelsFrame,
    camera::{self, Camera, Device},
};
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Default, PartialEq, Eq, Debug)]
enum Mode {
    #[default]
    Idle,
    Preview,
    Pending,
    OnAir,
}
#[derive(Debug, Clone, Copy)]
enum Button {
    Scan,
    Cycle,
    Preview,
    Take,
    Stop,
    Emergency,
}

#[derive(Default)]
pub(super) struct Live {
    scan: Option<Receiver<Result<Vec<Device>>>>,
    devices: Vec<Device>,
    selected: usize,
    camera: Option<Camera>,
    mode: Mode,
    preview: Option<Arc<RenderImage>>,
    presented: video::Presented,
    resolution: String,
    message: String,
}
impl Live {
    pub(super) fn running(&self) -> bool {
        self.mode != Mode::Idle
    }
    pub(super) fn on_air(&self) -> bool {
        self.mode == Mode::OnAir
    }
    pub(super) fn stop(&mut self) {
        self.mode = Mode::Idle;
        self.camera = None;
        self.preview = None;
        self.resolution.clear();
        self.message.clear();
    }
    pub(super) fn retire(&mut self, w: &Window) {
        self.presented.update(&self.preview, w);
    }
    fn scan(&mut self) -> Result<()> {
        ensure!(
            self.scan.is_none() && !self.running(),
            "Stop preview before scanning"
        );
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("freeshow-camera-list".into())
            .spawn(move || {
                let _ = tx.send(camera::devices());
            })?;
        self.devices.clear();
        self.selected = 0;
        self.message.clear();
        self.scan = Some(rx);
        Ok(())
    }
    fn scanned(&mut self) -> bool {
        let Some(scan) = &self.scan else {
            return false;
        };
        match scan.try_recv() {
            Ok(Ok(list)) => {
                self.devices = list;
                self.message = if self.devices.is_empty() {
                    "No video devices found".into()
                } else {
                    format!("{} video devices", self.devices.len())
                };
            }
            Ok(Err(e)) => self.message = e.to_string(),
            Err(TryRecvError::Empty) => return false,
            Err(TryRecvError::Disconnected) => self.message = "Device scan interrupted".into(),
        }
        self.scan = None;
        true
    }
}

fn button(cx: &Context<Desk>, label: &'static str, b: Button) -> Stateful<Div> {
    row()
        .h(px(30.))
        .id(SharedString::from(format!("cam-{b:?}")))
        .px_2()
        .bg(rgb(0x353b4a))
        .rounded_sm()
        .cursor_pointer()
        .hover(|s| s.bg(rgb(0x535a6b)))
        .child(label)
        .on_click(cx.listener(move |d, _, w, cx| {
            w.focus(&d.focus);
            if let Err(e) = d.camera_command(b) {
                d.live.message = e.to_string();
            }
            d.sync(cx);
        }))
}

impl Desk {
    fn camera_command(&mut self, b: Button) -> Result<()> {
        let live = &mut self.live;
        match b {
            Button::Scan => live.scan()?,
            Button::Cycle => {
                ensure!(
                    !live.running() && !live.devices.is_empty(),
                    "Scan before selecting a camera"
                );
                live.selected = (live.selected + 1) % live.devices.len();
            }
            Button::Preview => {
                ensure!(
                    self.page == "Camera" && !live.running(),
                    "Stop the current source first"
                );
                let device = live
                    .devices
                    .get(live.selected)
                    .ok_or_else(|| anyhow::anyhow!("Scan and choose a camera"))?;
                live.camera = Some(Camera::open(device)?);
                live.mode = Mode::Preview;
                live.message = "Waiting for a camera frame…".into();
            }
            Button::Take => {
                ensure!(self.page == "Camera" && !self.locked, "Output is locked");
                ensure!(
                    live.mode == Mode::Preview && live.preview.is_some(),
                    "Wait for a camera frame"
                );
                live.mode = Mode::Pending;
                live.message = "Waiting for the next frame…".into();
            }
            Button::Stop | Button::Emergency => {
                if live.on_air() {
                    self.screen.motion = None;
                }
                live.stop();
            }
        }
        Ok(())
    }
    // Return true only when the audience video layer changed. An operator-only
    // preview does not repaint or publish anything to any other window.
    pub(super) fn poll_live(&mut self, cx: &mut Context<Self>) -> bool {
        if self.live.scanned() {
            cx.notify();
        }
        if !self.live.running() {
            return false;
        }
        if self.page != "Camera" && !self.live.on_air() {
            self.live.stop();
            cx.notify();
            return false;
        }
        let Some(cam) = &self.live.camera else {
            return false;
        };
        let result = cam.poll().and_then(|f| match f {
            None => Ok(None),
            Some(frame) => self.camera_frame(frame).map(Some),
        });
        match result {
            Ok(None) => false,
            Ok(Some(air)) => {
                if !air {
                    cx.notify();
                }
                air
            }
            Err(e) => {
                let air = self.live.on_air();
                if air {
                    self.screen.motion = None;
                }
                self.live.stop();
                self.live.message = e.to_string();
                self.status = format!("Camera stopped • {e}");
                cx.notify();
                air
            }
        }
    }
    fn camera_frame(&mut self, frame: PixelsFrame) -> Result<bool> {
        let live = &mut self.live;
        ensure!(live.running(), "Camera is off");
        let PixelsFrame {
            width,
            height,
            bgra,
        } = frame;
        ensure!(
            width > 0
                && height > 0
                && width <= 1920
                && height <= 1080
                && bgra.len() == (width * height * 4) as usize,
            "Invalid camera frame"
        );
        let image = image::RgbaImage::from_raw(width, height, bgra)
            .ok_or_else(|| anyhow::anyhow!("Camera frame is incomplete"))?;
        let rendered = Arc::new(RenderImage::new([image::Frame::new(image)]));
        if live.resolution.is_empty() {
            live.resolution = format!("{width} × {height}");
        }
        if live.mode == Mode::Pending {
            if self.locked || self.page != "Camera" {
                live.mode = Mode::Preview;
            } else {
                self.decoder = None;
                self.linked_motion = None;
                self.advance_on_end = false;
                self.screen.hide_bg = false;
                live.preview = None;
                live.mode = Mode::OnAir;
                live.message.clear();
            }
        }
        if live.on_air() {
            self.screen.motion = Some(rendered);
            Ok(true)
        } else {
            if live.preview.is_none() {
                live.message.clear();
            }
            live.preview = Some(rendered);
            Ok(false)
        }
    }
    pub(crate) fn camera_alert(&self, head: Div, cx: &Context<Self>) -> Div {
        if !self.live.running() {
            return head;
        }
        head.child(
            button(
                cx,
                if self.live.on_air() {
                    "LIVE CAMERA • Stop"
                } else {
                    "Camera preview • Stop"
                },
                Button::Emergency,
            )
            .h_full()
            .ml_2()
            .font_weight(FontWeight::BOLD)
            .bg(rgb(if self.live.on_air() {
                0x9c2542
            } else {
                0x245652
            })),
        )
    }
    pub(crate) fn camera_panel(
        &self,
        main: Div,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let l = &self.live;
        let frame = if l.on_air() {
            &self.screen.motion
        } else {
            &l.preview
        };
        let name = l
            .devices
            .get(l.selected)
            .map(Device::name)
            .unwrap_or("Choose a video device");
        let state = match l.mode {
            Mode::Idle => "Off",
            Mode::Preview => "Private preview",
            Mode::Pending => "Taking camera",
            Mode::OnAir => "Live background",
        };
        let size = (width - 42.)
            .min((height - 214.) * 16. / 9.)
            .clamp(200., 960.);
        let mut panel = col()
            .id("camera-panel")
            .size_full()
            .overflow_y_scroll()
            .gap_3()
            .p_4()
            .child(
                row()
                    .gap_3()
                    .child(
                        div()
                            .text_color(rgb(0xff54b0))
                            .font_weight(FontWeight::BOLD)
                            .child("Live Camera"),
                    )
                    .child(
                        div()
                            .text_color(rgb(if l.on_air() { 0xff6878 } else { 0x99e5d2 }))
                            .child(state),
                    )
                    .child(l.resolution.clone()),
            )
            .child(
                row()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().child(name.to_owned()))
                    .when(!l.running() && l.scan.is_none(), |d| {
                        d.child(button(cx, "Scan", Button::Scan))
                    })
                    .when(!l.running() && l.devices.len() > 1, |d| {
                        d.child(button(cx, "Next device", Button::Cycle))
                    }),
            )
            .child(
                row()
                    .w(px(size))
                    .h(px(size * 9. / 16.))
                    .flex_none()
                    .justify_center()
                    .bg(rgb(0x0e0f14))
                    .map(|d| {
                        if let Some(frame) = frame {
                            d.child(
                                img(frame.clone())
                                    .size_full()
                                    .object_fit(ObjectFit::Contain),
                            )
                        } else {
                            d.child(if l.scan.is_some() {
                                "Scanning…"
                            } else if l.running() {
                                "Starting preview…"
                            } else {
                                "Camera off"
                            })
                        }
                    }),
            )
            .child(
                row()
                    .gap_2()
                    .when(!l.running() && !l.devices.is_empty(), |d| {
                        d.child(button(cx, "Start preview", Button::Preview))
                    })
                    .when(l.mode == Mode::Preview && l.preview.is_some(), |d| {
                        d.child(button(cx, "Take live", Button::Take).bg(rgb(0xc60876)))
                    })
                    .when(l.running(), |d| {
                        d.child(button(cx, "Stop camera", Button::Stop).bg(rgb(0x752737)))
                    }),
            );
        if !l.message.is_empty() {
            panel = panel.child(div().text_color(rgb(0xffcb78)).child(l.message.clone()));
        }
        main.child(panel.child(div().text_sm().text_color(rgb(0xc1c5d2))
      .child("Preview opens video only. Take live replaces the background behind your text. Leaving this page closes a private preview. A live camera stays on until you stop or replace it.")))
    }
}

#[cfg(test)]
impl Desk {
    /// This test injects generated BGRA frames. It never scans or opens hardware.
    pub(super) fn camera_check(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        fn pixels(v: u8) -> PixelsFrame {
            PixelsFrame {
                width: 8,
                height: 4,
                bgra: [v, 0, 0, 255].repeat(32),
            }
        }
        self.handle(Page("Camera"), w, cx);
        assert!(!self.live.running() && self.live.camera.is_none());
        assert!(self.camera_command(Button::Take).is_err());
        self.live.mode = Mode::Preview;
        assert!(!self.camera_frame(pixels(12)).unwrap());
        assert!(self.screen.motion.is_none());
        self.handle(Lock, w, cx);
        assert!(self.camera_command(Button::Take).is_err());
        self.handle(Lock, w, cx);
        self.camera_command(Button::Take).unwrap();
        assert!(self.screen.motion.is_none());
        self.handle(Lock, w, cx);
        assert!(!self.camera_frame(pixels(23)).unwrap());
        assert!(self.screen.motion.is_none());
        self.handle(Lock, w, cx);
        self.camera_command(Button::Take).unwrap();
        assert!(self.camera_frame(pixels(44)).unwrap());
        assert!(self.live.preview.is_none());
        assert_eq!(
            self.screen.motion.as_ref().unwrap().as_bytes(0).unwrap()[0],
            44
        );
        self.handle(Page("Show"), w, cx);
        assert!(self.camera_frame(pixels(55)).unwrap());
        self.camera_command(Button::Emergency).unwrap();
        assert!(!self.live.running() && self.screen.motion.is_none());
        self.live.mode = Mode::Preview;
        assert!(!self.poll_live(cx));
        assert!(!self.live.running());
    }
}

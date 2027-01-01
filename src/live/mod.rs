//! Video preview and the presentation use distinct render images. A manual
//! take switches at a fresh frame boundary so an old preview is never aired.
//! Capture state belongs to the operator window. Nothing is persisted.
mod api;
#[path = "../camera_item/live.rs"]
mod boxes;
mod ndi;
mod request;
use super::*;
use freeshow_media::{
    Frame as PixelsFrame,
    camera::{self, Camera, Device},
};
pub(crate) use request::SourceRequest;
use std::sync::mpsc::{self, Receiver, TryRecvError};

#[derive(Default, PartialEq, Eq, Debug)]
enum Mode {
    #[default]
    Idle,
    Consent,
    Preview,
    Pending,
    OnAir,
}
#[derive(Default, Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    #[default]
    Camera,
    Monitor,
    Window,
}
impl Kind {
    fn label(self) -> &'static str {
        match self {
            Self::Camera => "Live Camera",
            Self::Monitor => "Screen capture",
            Self::Window => "Application window",
        }
    }
    fn plural(self) -> &'static str {
        match self {
            Self::Camera => "cameras",
            Self::Monitor => "monitors",
            Self::Window => "application windows",
        }
    }
}
#[derive(Debug, Clone, Copy)]
enum Button {
    ReviewRoute(usize),
    AllowRoute,
    CancelRoute,
    Scan,
    #[cfg(windows)]
    ScanMonitors,
    #[cfg(windows)]
    ScanWindows,
    ReviewWindow(usize),
    Cycle,
    Preview,
    ConfirmPreview,
    Take,
    TakeBoxes,
    Stop,
    Emergency,
}

#[derive(Default)]
pub(super) struct Live {
    access: api::Access,
    serial: u64,
    ndi: ndi::Input,
    scan: Option<Receiver<Result<Vec<Device>>>>,
    devices: Vec<Device>,
    selected: usize,
    kind: Kind,
    dropped: u64,
    camera: Option<Camera>,
    boxes: bool,
    #[cfg(test)]
    test_pattern: bool,
    mode: Mode,
    preview: Option<Arc<RenderImage>>,
    presented: video::Presented,
    resolution: String,
    message: String,
}
impl Live {
    pub(super) fn running(&self) -> bool {
        matches!(self.mode, Mode::Preview | Mode::Pending | Mode::OnAir)
    }
    pub(super) fn on_air(&self) -> bool {
        self.mode == Mode::OnAir
    }
    pub(super) fn stop(&mut self) {
        if self.kind == Kind::Window {
            self.scan = None;
            self.devices.clear();
            self.selected = 0;
            self.kind = Kind::Camera;
        }
        self.access = api::Access::default();
        self.mode = Mode::Idle;
        self.ndi = ndi::Input::default();
        self.dropped = 0;
        self.camera = None;
        self.boxes = false;
        #[cfg(test)]
        {
            self.test_pattern = false;
        }
        self.preview = None;
        self.resolution.clear();
        self.message.clear();
    }
    // Do not leave a title list, consent dialog or pending Take armed when
    // the operator leaves the page or locks the presentation.
    fn guard_window(&mut self, visible: bool, locked: bool) -> bool {
        if self.kind == Kind::Window && !self.on_air() && (!visible || locked) {
            self.stop();
            true
        } else {
            false
        }
    }
    pub(super) fn retire(&mut self, w: &Window) {
        let frame = self.panel_frame().clone();
        self.presented.update(&frame, w);
    }
    fn scan(&mut self, scan: fn() -> Result<Vec<Device>>, kind: Kind) -> Result<()> {
        ensure!(
            self.scan.is_none() && self.mode == Mode::Idle && !self.ndi.visible(),
            "Stop preview before scanning"
        );
        let (tx, rx) = mpsc::sync_channel(1);
        std::thread::Builder::new()
            .name("freeshow-video-sources".into())
            .spawn(move || {
                let _ = tx.send(scan());
            })?;
        self.devices.clear();
        self.selected = 0;
        self.kind = kind;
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
                let label = self.kind.plural();
                self.message = if self.devices.is_empty() {
                    format!("No {label} found")
                } else {
                    format!("{} {label} found", self.devices.len())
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
        .bg(crate::theme::chrome(0x353b4a))
        .rounded_sm()
        .cursor_pointer()
        .hover(|s| s.bg(crate::theme::chrome(0x535a6b)))
        .child(crate::locale::tr(label))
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
        if matches!(b, Button::ReviewRoute(_) | Button::AllowRoute) {
            return self.source_permission(b);
        }
        let live = &mut self.live;
        live.cancel_approval();
        match b {
            Button::CancelRoute => return Ok(()),
            Button::ReviewRoute(_) | Button::AllowRoute => unreachable!(),
            Button::Scan => live.scan(camera::devices, Kind::Camera)?,
            #[cfg(windows)]
            Button::ScanMonitors => live.scan(camera::monitors, Kind::Monitor)?,
            #[cfg(windows)]
            Button::ScanWindows => {
                ensure!(
                    self.page == "Camera" && !self.locked,
                    "Unlock to list application windows"
                );
                live.scan(camera::application_windows, Kind::Window)?;
            }
            Button::ReviewWindow(index) => {
                ensure!(
                    self.page == "Camera"
                        && !self.locked
                        && live.kind == Kind::Window
                        && live.mode == Mode::Idle
                        && live.scan.is_none()
                        && index < live.devices.len(),
                    "Select a window from a recent scan"
                );
                live.selected = index;
                live.mode = Mode::Consent;
                live.message.clear();
            }
            Button::Cycle => {
                ensure!(
                    live.kind != Kind::Window
                        && live.mode == Mode::Idle
                        && !live.devices.is_empty(),
                    "Scan before selecting a source"
                );
                live.selected = (live.selected + 1) % live.devices.len();
            }
            Button::Preview | Button::ConfirmPreview => {
                let confirmed = matches!(b, Button::ConfirmPreview);
                ensure!(
                    self.page == "Camera"
                        && live.scan.is_none()
                        && if confirmed {
                            live.kind != Kind::Camera
                                && live.mode == Mode::Consent
                                && (live.kind != Kind::Window || !self.locked)
                        } else {
                            live.kind != Kind::Window && live.mode == Mode::Idle
                        },
                    "Select a video source first"
                );
                let device = live
                    .devices
                    .get(live.selected)
                    .ok_or_else(|| anyhow::anyhow!("Scan and choose a video source"))?;
                #[cfg(windows)]
                ensure!(
                    device.is_monitor() == (live.kind == Kind::Monitor)
                        && device.is_window() == (live.kind == Kind::Window),
                    "Source changed. Scan again."
                );
                if live.kind == Kind::Monitor && !confirmed {
                    live.mode = Mode::Consent;
                    live.message.clear();
                    return Ok(());
                }
                // A failed start cannot leave consent armed for a later attempt.
                live.mode = Mode::Idle;
                live.camera = Some(Camera::open(device)?);
                if live.kind == Kind::Window {
                    // Drop unrelated window titles as soon as one is chosen.
                    let chosen = live.devices.swap_remove(live.selected);
                    live.devices.clear();
                    live.devices.push(chosen);
                    live.selected = 0;
                }
                live.preview_started();
                live.message = "Waiting for a video frame…".into();
            }
            Button::Take | Button::TakeBoxes => {
                let boxes = matches!(b, Button::TakeBoxes);
                ensure!(
                    !boxes || live.local_camera() && self.screen.camera_count() > 0,
                    "Present a slide with a camera box first"
                );
                ensure!(self.page == "Camera" && !self.locked, "Output is locked");
                ensure!(
                    live.mode == Mode::Preview && live.preview.is_some(),
                    "Wait for a video frame"
                );
                ensure!(
                    live.kind != Kind::Window || live.camera.is_some(),
                    "The window preview ended"
                );
                if let Some(session) = &live.camera {
                    session.discard_preview()?;
                } else if live.ndi.visible() {
                    live.ndi.discard_preview()?;
                }
                live.boxes = boxes;
                live.mode = Mode::Pending;
                live.message = "Waiting for the next frame…".into();
            }
            Button::Stop | Button::Emergency => {
                if live.on_air() && !live.routed() {
                    self.screen.motion = None;
                    self.screen.camera_item = None;
                }
                live.stop();
            }
        }
        Ok(())
    }
    // Return true only when the audience video layer changed. An operator-only
    // preview does not repaint or publish anything to any other window.
    pub(super) fn poll_live(&mut self, cx: &mut Context<Self>) -> bool {
        if self.guard_source() {
            self.sync_displays(cx);
            cx.notify();
        }
        self.poll_ndi_scan(cx);
        if self.live.guard_window(self.page == "Camera", self.locked) {
            cx.notify();
            return false;
        }
        if self.live.scanned() {
            cx.notify();
        }
        if self.page != "Camera" && self.live.mode != Mode::Idle && !self.live.on_air() {
            self.live.stop();
            cx.notify();
            return false;
        }
        let poll = if let Some(cam) = &self.live.camera {
            cam.poll_with_drops()
        } else if let Some(stream) = &mut self.live.ndi.stream {
            stream.poll()
        } else {
            return false;
        };
        let result = poll.and_then(|(f, dropped)| {
            self.live.dropped = dropped;
            match f {
                None => Ok(None),
                Some(frame) => self.camera_frame(frame).map(Some),
            }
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
                if air && !self.live.routed() {
                    self.screen.motion = None;
                    self.screen.camera_item = None;
                }
                let network = self.live.ndi.active();
                let kind = self.live.kind;
                self.live.stop();
                self.live.message = e.to_string();
                let source = if network {
                    if self.page == "Camera" {
                        self.live.ndi.lost();
                    }
                    "NDI input"
                } else {
                    kind.label()
                };
                self.status = format!("{source} stopped • {e}");
                cx.notify();
                air
            }
        }
    }
    fn camera_frame(&mut self, frame: PixelsFrame) -> Result<bool> {
        let live = &mut self.live;
        ensure!(live.running(), "Video source is off");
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
            "Invalid video frame"
        );
        let image = image::RgbaImage::from_raw(width, height, bgra)
            .ok_or_else(|| anyhow::anyhow!("Video frame is incomplete"))?;
        let rendered = Arc::new(RenderImage::new([image::Frame::new(image)]));
        if live.resolution.is_empty() {
            live.resolution = format!("{width} × {height}");
        }
        if live.mode == Mode::Pending {
            if self.locked
                || self.page != "Camera"
                || live.boxes && (!live.local_camera() || self.screen.camera_count() == 0)
            {
                live.boxes = false;
                live.mode = Mode::Preview;
                live.message = "Take canceled".into();
            } else {
                if !live.routed() {
                    self.decoder = None;
                    self.linked_motion = None;
                    self.advance_on_end = false;
                    self.screen.hide_bg = false;
                }
                live.preview = None;
                live.mode = Mode::OnAir;
                live.message.clear();
            }
        }
        if live.on_air() {
            if live.routed() {
                live.publish_routed(rendered);
            } else if live.boxes {
                ensure!(live.local_camera(), "Camera source changed");
                self.screen.motion = None;
                self.screen.camera_item = Some(rendered);
            } else {
                self.screen.camera_item = None;
                self.screen.motion = Some(rendered);
            }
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
                match (self.live.kind, self.live.on_air()) {
                    (_, true) if self.live.ndi.active() => "LIVE NDI • Stop",
                    (_, false) if self.live.ndi.active() => "NDI preview • Stop",
                    (Kind::Window, true) => "LIVE WINDOW • Stop",
                    (Kind::Window, false) => "Window preview • Stop",
                    (Kind::Monitor, true) => "LIVE SCREEN • Stop",
                    (Kind::Monitor, false) => "Screen preview • Stop",
                    (Kind::Camera, true) => "LIVE CAMERA • Stop",
                    (Kind::Camera, false) => "Camera preview • Stop",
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

    pub(super) fn live_tray(&self, cx: &Context<Self>) -> (Div, Div) {
        let l = &self.live;
        let mut controls = row().gap_2().child(ui::button(
            cx,
            "display",
            "Sources and preview",
            Page("Camera"),
        ));
        if l.mode == Mode::Idle && l.scan.is_none() && !l.ndi.visible() {
            controls = controls.child(button(cx, "Scan cameras", Button::Scan));
            #[cfg(windows)]
            {
                controls = controls.child(button(cx, "Scan monitors", Button::ScanMonitors));
            }
            if l.devices.len() > 1 {
                controls = controls.child(button(cx, "Next source", Button::Cycle));
            }
        } else if l.running() {
            controls = controls.child(button(cx, "Stop capture", Button::Stop).bg(rgb(0x9c2542)));
        }
        let mut body = col().gap_1();
        if let Some(src) = l.ndi.selected() {
            body = body.child(div().truncate().child(src.name().to_string()));
        } else if l.kind == Kind::Window {
            body = body.child("Application window");
        } else if let Some(src) = l.devices.get(l.selected) {
            body = body.child(div().truncate().child(src.name().to_string()));
        }
        if l.on_air() {
            body = body.child("Live background").child(l.resolution.clone());
        } else {
            body = body
                .child("Select Sources and preview to review the source before taking it live.");
        }
        body = body.child(l.message.clone());
        (controls, body)
    }
    pub(crate) fn camera_panel(
        &self,
        main: Div,
        width: f32,
        height: f32,
        cx: &Context<Self>,
    ) -> Div {
        let l = &self.live;
        if l.ndi.visible() {
            return self.ndi_panel(main, width, height, cx);
        }
        let frame = if l.on_air() && !l.routed() {
            self.screen.program_frame()
        } else {
            l.panel_frame()
        };
        let name = l
            .devices
            .get(l.selected)
            .map(Device::name)
            .unwrap_or(match l.kind {
                Kind::Monitor => "Choose a monitor",
                Kind::Window => "Choose an application window",
                Kind::Camera => "Choose a camera",
            });
        let state = match l.mode {
            Mode::Idle => "Off",
            Mode::Consent => "Review selection",
            Mode::Preview => "Private preview",
            Mode::Pending => "Taking live",
            Mode::OnAir if l.boxes => "Live in slide boxes",
            Mode::OnAir => "Live background",
        };
        let size = (width - 42.)
            .min((height - if l.kind != Kind::Camera { 282. } else { 214. }) * 16. / 9.)
            .clamp(200., 960.);
        let title = l.kind.label();
        let mut panel = col()
            .id("camera-panel")
            .size_full()
            .overflow_y_scroll()
            .gap_3()
            .p_4()
            .child(
                row()
                    .gap_3()
                    .flex_wrap()
                    .flex_none()
                    .child(
                        div()
                            .text_color(crate::theme::chrome(0xff54b0))
                            .font_weight(FontWeight::BOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_color(rgb(if l.on_air() { 0xff6878 } else { 0x99e5d2 }))
                            .child(state),
                    )
                    .child(l.resolution.clone())
                    .when(l.dropped > 0, |d| d.child(format!("{} dropped", l.dropped))),
            );
        if l.mode == Mode::Idle && l.scan.is_none() {
            let scans = row().flex_none().flex_wrap().gap_2().child(button(
                cx,
                "Scan cameras",
                Button::Scan,
            ));
            #[cfg(windows)]
            let scans = scans
                .child(button(cx, "Scan monitors", Button::ScanMonitors))
                .when(!self.locked, |d| {
                    d.child(button(cx, "Scan windows", Button::ScanWindows))
                });
            let scans = scans.when(cfg!(all(windows, target_arch = "x86_64")), |row| {
                row.child(ndi::open(cx))
            });
            panel = panel.child(scans);
        }
        if l.kind == Kind::Window && l.mode == Mode::Idle {
            let note = if l.scan.is_some() {
                "Listing application windows…".to_owned()
            } else {
                l.message.clone()
            };
            const HELP: &str = "Review a visible application window before opening a private preview. FreeShow, minimized windows and child dialogs are excluded.";
            panel = panel
                .child(
                    row()
                        .gap_2()
                        .flex_none()
                        .child(button(cx, "Cancel", Button::Stop))
                        .child(note),
                )
                .child(div().flex_none().text_sm().child(HELP));
            for (i, window) in l.devices.iter().enumerate() {
                panel = panel.child(
                    row()
                        .gap_3()
                        .flex_none()
                        .child(button(cx, "Review…", Button::ReviewWindow(i)))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .truncate()
                                .child(window.name().to_owned()),
                        ),
                );
            }
            return main.child(panel);
        }
        let mut source = row()
            .gap_2()
            .flex_none()
            .child(div().flex_1().min_w_0().truncate().child(name.to_owned()));
        if l.mode == Mode::Idle && l.devices.len() > 1 {
            let next = if l.kind == Kind::Monitor {
                "Next monitor"
            } else {
                "Next camera"
            };
            source = source.child(button(cx, next, Button::Cycle));
        }
        panel = panel.child(source);
        if l.mode == Mode::Consent {
            const MONITOR_WARNING: &str = "The entire monitor will be visible, including private windows and notifications. Move FreeShow and the audience output off this monitor to avoid feedback. No audio is captured.";
            const WINDOW_WARNING: &str = "This captures the whole selected window, including its title and content changes. Use a dedicated window and remove private content. Take live also sends this feed to any active audience broadcast. No audio is captured.";
            let (warning, confirm) = if l.kind == Kind::Window {
                (WINDOW_WARNING, "Preview this window")
            } else {
                (MONITOR_WARNING, "Preview this monitor")
            };
            panel = panel.child(
                col()
                    .gap_2()
                    .p_3()
                    .flex_none()
                    .bg(rgb(0x4b3136))
                    .rounded_sm()
                    .child(
                        div()
                            .font_weight(FontWeight::BOLD)
                            .child(format!("Preview {name}?")),
                    )
                    .child(warning)
                    .child(
                        row()
                            .flex_wrap()
                            .gap_2()
                            .child(button(cx, "Cancel", Button::Stop))
                            .child(button(cx, confirm, Button::ConfirmPreview).bg(rgb(0x9c2542))),
                    ),
            );
        }
        let view = row()
            .w(px(size))
            .h(px(size * 9. / 16.))
            .flex_none()
            .justify_center()
            .bg(rgb(0x0e0f14));
        let view = if let Some(frame) = frame {
            view.child(
                img(frame.clone())
                    .size_full()
                    .object_fit(ObjectFit::Contain),
            )
        } else {
            view.child(if l.scan.is_some() {
                "Scanning…"
            } else if l.running() {
                "Starting preview…"
            } else if l.kind == Kind::Monitor {
                "Screen capture off"
            } else if l.kind == Kind::Window {
                "Window capture off"
            } else {
                "Camera off"
            })
        };
        let mut actions = row().gap_2().flex_wrap().flex_none();
        if l.mode == Mode::Idle && !l.devices.is_empty() {
            let start = if l.kind == Kind::Monitor {
                "Preview monitor…"
            } else {
                "Start preview"
            };
            actions = actions.child(button(cx, start, Button::Preview));
        }
        if l.mode == Mode::Preview && l.preview.is_some() && !self.locked {
            actions = actions
                .child(button(cx, "Take live", Button::Take).bg(crate::theme::chrome(0xc60876)));
            if l.local_camera() {
                let count = self.screen.camera_count();
                if count > 0 {
                    actions = actions
                        .child(button(cx, "Take to boxes", Button::TakeBoxes))
                        .child(format!(
                            "Routes to {count} camera box(es) on this slide until the next take."
                        ));
                }
            }
        }
        if l.running() {
            let stop = match l.kind {
                Kind::Window => "Stop window capture",
                Kind::Monitor => "Stop screen capture",
                Kind::Camera => "Stop camera",
            };
            actions = actions.child(button(cx, stop, Button::Stop).bg(rgb(0x9c2542)));
            if self.locked && !l.on_air() {
                actions = actions.child("Output locked");
            }
        }
        if l.kind == Kind::Window {
            panel =
                panel.child(div().flex_none().text_color(rgb(0xffcb78)).child(
                    "Minimizing, resizing, closing or changing the window title ends capture.",
                ));
        }
        panel = panel
            .child(view)
            .child(actions)
            .child(self.source_controls(cx));
        if !l.message.is_empty() {
            panel = panel.child(div().text_color(rgb(0xffcb78)).child(l.message.clone()));
        }
        const HELP: &str = "Preview opens video only. Take live replaces the background behind your text. Leaving this page closes a private preview. A live source stays on until you stop or replace it.";
        main.child(panel.child(div().text_sm().text_color(rgb(0xc1c5d2)).child(HELP)))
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
        // A synthetic preview with no bound window can never be taken.
        self.live.kind = Kind::Window;
        assert!(self.camera_command(Button::ReviewWindow(0)).is_err());
        assert!(self.camera_command(Button::Preview).is_err());
        self.live.mode = Mode::Preview;
        assert!(!self.camera_frame(pixels(6)).unwrap());
        assert!(self.camera_command(Button::Take).is_err());
        assert!(self.screen.motion.is_none());
        self.camera_command(Button::Stop).unwrap();
        // The monitor warning is not a capture session. It cannot feed
        // preview pixels, go live, or stay armed when leaving this page.
        self.live.kind = Kind::Monitor;
        assert!(self.camera_command(Button::ConfirmPreview).is_err());
        self.live.mode = Mode::Consent;
        assert!(!self.live.running());
        assert!(self.camera_frame(pixels(3)).is_err());
        assert!(self.camera_command(Button::Take).is_err());
        self.handle(Page("Show"), w, cx);
        assert!(!self.poll_live(cx));
        assert_eq!(self.live.mode, Mode::Idle);
        self.handle(Page("Camera"), w, cx);
        assert!(self.camera_command(Button::ConfirmPreview).is_err());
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
        self.live.kind = Kind::Camera;
        self.live.mode = Mode::Preview;
        assert!(!self.poll_live(cx));
        assert!(!self.live.running());
    }
}

#[cfg(test)]
mod window_tests {
    use super::{Kind, Live, Mode};
    #[test]
    fn private_window_selection_is_abandoned_but_lock_preserves_an_active_output() {
        for mode in [Mode::Idle, Mode::Consent, Mode::Preview, Mode::Pending] {
            let mut live = Live {
                mode,
                kind: Kind::Window,
                selected: 3,
                message: "private selection".into(),
                ..Default::default()
            };
            assert!(!live.guard_window(true, false));
            assert!(live.guard_window(true, true));
            assert_eq!(live.kind, Kind::Camera);
            assert!(live.message.is_empty() && live.selected == 0 && !live.running());
        }
        let mut live = Live {
            mode: Mode::Pending,
            kind: Kind::Window,
            ..Default::default()
        };
        assert!(live.guard_window(false, false));
        let mut air = Live {
            mode: Mode::OnAir,
            kind: Kind::Window,
            ..Default::default()
        };
        assert!(!air.guard_window(false, true));
        assert!(air.on_air());
        air.stop();
        assert!(!air.running());
        assert_eq!(air.kind, Kind::Camera);
    }
}

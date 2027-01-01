//! Only the local operator can open a source. A one-use grant may take
//! the existing preview to one reviewed, already open audience window.
use super::{Button, Desk, Kind, Live, Mode, SourceRequest, button, request::Source};
use crate::{Output, recording::Grant, row};
use anyhow::{Context as _, Result, ensure};
use gpui::{Context, Div, ParentElement, RenderImage, Styled, WindowHandle, div, rgb};
use serde_json::{Value, json};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

type Audience = WindowHandle<Output>;

#[derive(Clone, PartialEq)]
struct Destination {
    window: Audience,
    index: usize,
    id: String,
    name: String,
}
impl Destination {
    fn matches(&self, index: usize, window: Option<Audience>) -> bool {
        index == self.index && window == Some(self.window)
    }
}
struct Review {
    destination: Destination,
    source: Source,
    serial: u64,
    time: Grant<()>,
}
struct Permission {
    review: Review,
    id: String,
}
struct Route {
    destination: Destination,
    deadline: Instant,
    generation: u64,
    frame: Option<Arc<RenderImage>>,
}
#[derive(Default)]
pub(super) struct Access {
    review: Option<Review>,
    approved: Option<Permission>,
    route: Option<Route>,
}

impl Live {
    pub(super) fn preview_started(&mut self) {
        self.serial = self.serial.wrapping_add(1);
        self.access = Access::default();
        self.mode = Mode::Preview;
    }
    pub(super) fn cancel_approval(&mut self) {
        self.access.review = None;
        self.access.approved = None;
    }
    fn source(&self) -> Option<Source> {
        if self.mode != Mode::Preview || self.preview.is_none() || self.scan.is_some() {
            return None;
        }
        if self.ndi.active() {
            return Some(Source::Ndi);
        }
        #[cfg(test)]
        if self.test_pattern {
            return Some(match self.kind {
                Kind::Camera => Source::Camera,
                Kind::Monitor => Source::Monitor,
                Kind::Window => Source::Window,
            });
        }
        if self.ndi.visible() || self.camera.is_none() || self.devices.get(self.selected).is_none()
        {
            return None;
        }
        Some(match self.kind {
            Kind::Camera => Source::Camera,
            Kind::Monitor => Source::Monitor,
            Kind::Window => Source::Window,
        })
    }
    pub(super) fn routed(&self) -> bool {
        self.access.route.is_some()
    }
    pub(crate) fn source_frame(
        &self,
        index: usize,
        window: Option<Audience>,
    ) -> Option<Arc<RenderImage>> {
        let route = self.access.route.as_ref()?;
        route
            .destination
            .matches(index, window)
            .then(|| route.frame.clone())
            .flatten()
    }
    pub(super) fn panel_frame(&self) -> &Option<Arc<RenderImage>> {
        if let Some(route) = &self.access.route
            && route.frame.is_some()
        {
            &route.frame
        } else {
            &self.preview
        }
    }
    pub(super) fn publish_routed(&mut self, frame: Arc<RenderImage>) {
        if let Some(route) = &mut self.access.route {
            route.frame = Some(frame);
        }
    }
    pub(super) fn route_label(&self) -> Option<String> {
        let route = self.access.route.as_ref()?;
        Some(format!("Audience output • {}", route.destination.name))
    }
}

impl Desk {
    fn output_candidate(&self, index: usize) -> Option<Destination> {
        if self.screen.hide_bg || self.screen.scenes.active() {
            return None;
        }
        let window = self.outputs.get(index).copied().flatten()?;
        let id = self.displays.source_output_id(index)?;
        Some(Destination {
            window,
            index,
            id: id.to_owned(),
            name: self.displays.title(index),
        })
    }
    fn destination_ready(&self, d: &Destination) -> bool {
        d.matches(d.index, self.outputs.get(d.index).copied().flatten())
            && !self.screen.hide_bg
            && !self.screen.scenes.active()
            && self.displays.source_output_id(d.index) == Some(d.id.as_str())
    }
    fn source_generation(&self) -> Option<u64> {
        (self.page == "Camera" && !self.locked && self.api_running()).then(|| self.api_generation())
    }
    fn review_current(&self, review: &Review, generation: Option<u64>, now: Instant) -> bool {
        review.time.current(generation, now)
            && review.serial == self.live.serial
            && Some(review.source) == self.live.source()
            && self.destination_ready(&review.destination)
            && review.destination.name == self.displays.title(review.destination.index)
    }

    pub(super) fn source_permission(&mut self, action: Button) -> Result<()> {
        let generation = self
            .source_generation()
            .context("Open Sources and preview and enable the local API")?;
        let review = self.live.access.review.take();
        self.live.cancel_approval();
        let source = self.live.source().context("Wait for a private preview")?;
        match action {
            Button::ReviewRoute(index) => {
                let destination = self
                    .output_candidate(index)
                    .context("Choose a visible audience output")?;
                self.live.access.review = Some(Review {
                    source,
                    destination,
                    serial: self.live.serial,
                    time: Grant::new(generation, ()),
                });
            }
            Button::AllowRoute => {
                let mut review = review.context("Review the output first")?;
                ensure!(
                    self.review_current(&review, Some(generation), Instant::now()),
                    "Source or destination changed. Review again."
                );
                review.time = Grant::new(generation, ());
                self.live.access.approved = Some(Permission {
                    review,
                    id: crate::show::id(),
                });
            }
            _ => anyhow::bail!("Review the destination"),
        }
        self.live.message.clear();
        Ok(())
    }
    pub(crate) fn source_permissions(&self) -> Value {
        let Some(p) = &self.live.access.approved else {
            return json!([]);
        };
        if !self.review_current(&p.review, self.source_generation(), Instant::now()) {
            return json!([]);
        }
        json!([p.review.source.describe(&p.id, &p.review.destination.id)])
    }
    pub(crate) fn api_source(
        &mut self,
        request: SourceRequest,
        queued: Instant,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let generation = self
            .source_generation()
            .context("Local API permission unavailable")?;
        let p = self
            .live
            .access
            .approved
            .take()
            .context("Approve this preview first")?;
        cx.notify();
        let now = Instant::now();
        ensure!(
            self.review_current(&p.review, Some(generation), now)
                && request.matches(p.review.source, &p.id, &p.review.destination.id),
            "Review the current preview and destination"
        );
        p.review.time.redeem(generation, queued, now)?;
        let destination = p.review.destination;
        ensure!(
            destination.window.read(cx).is_ok_and(|o| !o.stage),
            "Audience window closed"
        );
        self.start_routed_take(destination, generation, now)
    }

    fn start_routed_take(
        &mut self,
        destination: Destination,
        generation: u64,
        now: Instant,
    ) -> Result<()> {
        // Reuse the same frame barrier as the local Take button. Keep this
        // window's frames out of the master screen, scene copies and stage.
        self.camera_command(Button::Take)?;
        self.live.access.route = Some(Route {
            destination,
            generation,
            deadline: now + Duration::from_secs(6),
            frame: None,
        });
        Ok(())
    }
    pub(crate) fn guard_source(&mut self) -> bool {
        let access = &self.live.access;
        if let Some(route) = &access.route {
            let pending = route.frame.is_none();
            if !self.destination_ready(&route.destination)
                || pending
                    && (self.source_generation() != Some(route.generation)
                        || Instant::now() >= route.deadline)
            {
                self.live.stop();
                self.status = "Source stopped • Destination or pending approval changed".into();
                return true;
            }
        } else if let Some(review) = access
            .review
            .as_ref()
            .or_else(|| access.approved.as_ref().map(|p| &p.review))
            && !self.review_current(review, self.source_generation(), Instant::now())
        {
            self.live.cancel_approval();
            return true;
        }
        false
    }
    pub(super) fn source_controls(&self, cx: &Context<Self>) -> Div {
        let mut line = row().flex_none().gap_2().flex_wrap().text_sm();
        if let Some(label) = self.live.route_label() {
            return line.child(label);
        }
        if self.live.source().is_none() || self.source_generation().is_none() {
            return line;
        }
        if let Some(p) = &self.live.access.approved {
            return line
                .child(button(cx, "Revoke API take", Button::CancelRoute))
                .child(div().text_color(rgb(0xffcf88)).child(format!(
                    "API take allowed once to {} • Leave this page to revoke",
                    p.review.destination.name
                )));
        }
        if let Some(r) = &self.live.access.review {
            return line.child(format!("Allow any authenticated local client to take this preview live once to {} within 30 seconds? Future frames, notifications and private content may appear in broadcasts and recordings of this output.",r.destination.name))
                .child(button(cx,"Cancel",Button::CancelRoute))
                .child(button(cx,"Allow API take once",Button::AllowRoute).bg(rgb(0x9c2542)));
        }
        let mut count = 0;
        for index in 0..self.outputs.len() {
            if let Some(d) = self.output_candidate(index) {
                count += 1;
                line = line.child(
                    row()
                        .gap_1()
                        .child(button(cx, "Review API take…", Button::ReviewRoute(index)))
                        .child(d.name),
                );
            }
        }
        if count == 0 {
            line=line.child("For API take, open an audience output, show its background and clear active scenes.");
        }
        line
    }
}

#[cfg(test)]
impl Desk {
    // The isolated operator scenario already has a real GPUI audience and
    // stage window open. Only generated 8 x 4 BGRA images feed the preview.
    pub(crate) fn exercise_preview_routes(&mut self, w: &mut gpui::Window, cx: &mut Context<Self>) {
        use crate::{
            Cmd::{Lock, Page},
            json,
        };
        let pixel = |v: u8| super::PixelsFrame {
            width: 8,
            height: 4,
            bgra: [v, 0, 0, 255].repeat(32),
        };
        let query = json!({"action":"get_live_source_permissions"});
        self.handle(Page("Camera"), w, cx);
        assert!(self.api_running() && self.live.camera.is_none() && !self.live.ndi.active());
        assert!(self.output_candidate(0).is_some() && self.output_candidate(1).is_none());
        self.live.kind = Kind::Camera;
        self.live.test_pattern = true;
        self.live.preview_started();
        assert!(self.camera_command(Button::ReviewRoute(0)).is_err());
        assert!(!self.camera_frame(pixel(21)).unwrap());
        assert!(self.camera_command(Button::AllowRoute).is_err());
        assert!(self.camera_command(Button::ReviewRoute(1)).is_err());
        self.camera_command(Button::ReviewRoute(0)).unwrap();
        assert_eq!(self.source_permissions(), json!([]));
        self.camera_command(Button::AllowRoute).unwrap();
        let first = self.source_permissions()[0].clone();
        assert_eq!(first["action"], "start_camera");
        self.camera_command(Button::CancelRoute).unwrap();
        assert!(!self.deliver_source(&first, w, cx));
        self.camera_command(Button::ReviewRoute(0)).unwrap();
        self.camera_command(Button::AllowRoute).unwrap();
        self.handle(Lock, w, cx);
        self.handle(Lock, w, cx);
        assert_eq!(self.source_permissions(), json!([]));
        assert!(self.live.source().is_some());
        self.camera_command(Button::ReviewRoute(0)).unwrap();
        self.camera_command(Button::AllowRoute).unwrap();
        let second = self.source_permissions()[0].clone();
        assert_ne!(first["id"], second["id"]);
        assert!(!self.deliver_source(&first, w, cx));
        assert!(!self.deliver_source(&second, w, cx));
        self.camera_command(Button::ReviewRoute(0)).unwrap();
        self.camera_command(Button::AllowRoute).unwrap();
        let request = self.api_request(&query, w, cx).unwrap().unwrap()["data"][0].clone();
        assert_eq!(request["outputId"], "audience");
        assert!(self.deliver_source(&request, w, cx));
        assert!(self.live.routed() && self.live.mode == Mode::Pending);
        assert!(!self.deliver_source(&request, w, cx));
        assert!(self.live.source_frame(0, self.outputs[0]).is_none());
        assert!(self.camera_frame(pixel(91)).unwrap());
        self.display_video(cx);
        let frame = self.live.source_frame(0, self.outputs[0]).unwrap();
        assert_eq!(frame.as_bytes(0).unwrap()[0], 91);
        assert!(self.live.source_frame(0, self.outputs[1]).is_none());
        assert!(self.live.source_frame(1, self.outputs[0]).is_none());
        assert!(self.live.source_frame(0, None).is_none());
        for _ in 0..2 {
            assert!(
                self.screen
                    .motion
                    .as_ref()
                    .is_none_or(|i| !Arc::ptr_eq(&frame, i))
            );
            let audience = self.outputs[0].unwrap().read(cx).unwrap();
            assert!(
                audience
                    .scene
                    .motion
                    .as_ref()
                    .is_some_and(|i| Arc::ptr_eq(&frame, i))
            );
            let stage = self.outputs[1].unwrap().read(cx).unwrap();
            assert!(
                stage
                    .scene
                    .motion
                    .as_ref()
                    .is_none_or(|i| !Arc::ptr_eq(&frame, i))
            );
            self.sync_displays(cx);
        }
        self.camera_command(Button::Emergency).unwrap();
        self.sync(cx);
        assert!(self.live.source_frame(0, self.outputs[0]).is_none());
        assert!(
            self.scene_for(0)
                .motion
                .as_ref()
                .is_none_or(|i| !Arc::ptr_eq(&frame, i))
        );
        self.live.kind = Kind::Monitor;
        self.live.test_pattern = true;
        self.live.preview_started();
        assert!(!self.camera_frame(pixel(1)).unwrap());
        self.camera_command(Button::ReviewRoute(0)).unwrap();
        self.camera_command(Button::AllowRoute).unwrap();
        let request = self.source_permissions()[0].clone();
        assert_eq!(request["action"], "start_screen");
        assert!(self.deliver_source(&request, w, cx));
        self.handle(Lock, w, cx);
        self.handle(Lock, w, cx);
        assert!(!self.live.running() && !self.live.routed());
        self.handle(Page("Show"), w, cx);
    }
}

#[cfg(test)]
mod tests {
    use super::{Kind, Live, Mode, Source};
    use gpui::RenderImage;
    use std::sync::Arc;
    #[test]
    fn stale_images_or_unopened_video_sessions_cannot_be_granted() {
        let mut live = Live::default();
        assert!(live.source().is_none());
        live.preview_started();
        let serial = live.serial;
        assert!(live.source().is_none());
        live.preview = Some(Arc::new(RenderImage::new([image::Frame::new(
            image::RgbaImage::new(8, 4),
        )])));
        assert!(live.source().is_none());
        live.test_pattern = true;
        assert_eq!(live.source(), Some(Source::Camera));
        live.kind = Kind::Monitor;
        assert_eq!(live.source(), Some(Source::Monitor));
        live.kind = Kind::Window;
        assert_eq!(live.source(), Some(Source::Window));
        for mode in [Mode::Idle, Mode::Consent, Mode::Pending, Mode::OnAir] {
            live.mode = mode;
            assert!(live.source().is_none());
        }
        live.stop();
        live.preview_started();
        assert_ne!(serial, live.serial);
        assert!(!live.test_pattern && live.preview.is_none() && live.source().is_none());
    }
}

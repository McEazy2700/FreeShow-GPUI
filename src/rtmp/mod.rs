//! A single reviewed audience output, never a stage, arbitrary window, or
//! file. Credentials are used once and never included in service snapshots.
use super::*;
use crate::{microphone::mp4::Permission, recording::Grant};
use anyhow::Context as _;
use freeshow_media::broadcast::record::live::Live;
mod client;
mod send;
mod view;

#[derive(Debug, Clone, Copy, PartialEq)]
enum Protocol {
    Rtmp,
    Whip,
}
impl Protocol {
    fn name(self) -> &'static str {
        match self {
            Self::Rtmp => "RTMP",
            Self::Whip => "WebRTC",
        }
    }
    fn endpoint(self, w: &mut Window, cx: &mut Context<Desk>) -> Field {
        match self {
            Self::Rtmp => field("", "rtmps://server.example.org/live", 1, w, cx),
            Self::Whip => cx.new(|cx| {
                InputState::new(w, cx)
                    .masked(true)
                    .placeholder("WHIP endpoint")
            }),
        }
    }
}
enum Target {
    Rtmp(client::Target),
    Whip(crate::whip::http::Target),
}
impl Target {
    fn server(&self) -> String {
        match self {
            Self::Rtmp(t) => t.server(),
            Self::Whip(t) => t.server(),
        }
    }
    fn parse(protocol: Protocol, server: &str, secret: &str) -> Result<Self> {
        Ok(match protocol {
            Protocol::Rtmp => Self::Rtmp(client::Target::parse(server, secret)?),
            Protocol::Whip => Self::Whip(crate::whip::http::Target::parse(server, secret)?),
        })
    }
}

#[derive(Clone, PartialEq)]
struct Source {
    protocol: Protocol,
    index: usize,
    window: WindowHandle<Output>,
    title: String,
    size: [i32; 2],
    mic: Option<Permission>,
    fps: u32,
    bitrate: u32,
}
impl Source {
    #[cfg(windows)]
    fn review_size(window: WindowHandle<Output>, cx: &mut Context<Desk>) -> Result<[i32; 2]> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        window.update(cx, |output, w, _| {
            ensure!(!output.stage, "Stage output is private");
            let handle = HasWindowHandle::window_handle(&*w)
                .map_err(|_| anyhow::anyhow!("Output unavailable"))?;
            let RawWindowHandle::Win32(native) = handle.as_raw() else {
                anyhow::bail!("Windows audience output required")
            };
            Live::review_size(native.hwnd.get())
        })?
    }
    #[cfg(not(windows))]
    fn review_size(_: WindowHandle<Output>, _: &mut Context<Desk>) -> Result<[i32; 2]> {
        anyhow::bail!("Windows audience output required")
    }

    fn current(&self, desk: &Desk, cx: &App) -> bool {
        desk.record_target(self.index, cx) == Some(self.window)
            && self.title == desk.displays.title(self.index)
            && self.mic.as_ref().is_none_or(|m| m.active())
    }
    #[cfg(windows)]
    fn attach(&self, worker: &send::Worker, cx: &mut Context<Desk>) -> Result<Live> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        self.window.update(cx, |output, w, _| {
            ensure!(!output.stage, "Stage output is private");
            let handle = HasWindowHandle::window_handle(&*w)
                .map_err(|_| anyhow::anyhow!("Output unavailable"))?;
            let RawWindowHandle::Win32(native) = handle.as_raw() else {
                anyhow::bail!("Windows audience output required")
            };
            let audio = self.mic.as_ref().map(|m| m.attach_rtmp()).transpose()?;
            let start = match self.protocol {
                Protocol::Rtmp => Live::start,
                Protocol::Whip => Live::start_whip,
            };
            let (encoder, rx) = start(native.hwnd.get(), self.size, self.fps, self.bitrate, audio)?;
            worker.attach(rx)?;
            Ok(encoder)
        })?
    }
    #[cfg(not(windows))]
    fn attach(&self, _: &send::Worker, _: &mut Context<Desk>) -> Result<Live> {
        anyhow::bail!("Windows audience output required")
    }
}
struct Session {
    source: Source,
    server: String,
    publisher: send::Worker,
    encoder: Option<Live>,
    sent: u64,
    stopping: bool,
}
impl Session {
    fn stop(&mut self) {
        self.stopping = true;
        self.publisher.stop();
        if let Some(encoder) = self.encoder.as_mut() {
            encoder.stop()
        }
    }
    fn poll(&mut self, cx: &mut Context<Desk>) -> Result<bool> {
        if let Some(result) = self.publisher.finished() {
            if !self.stopping {
                // Capture failure drops the packet sender. Prefer its
                // diagnostic to a simultaneous receiver disconnect.
                if let Some(Err(error)) = self.encoder.as_mut().and_then(Live::finished) {
                    return Err(error);
                }
                result?
            }
            return Ok(true);
        }
        if self.stopping {
            return Ok(false);
        }
        if let Some(encoder) = &mut self.encoder {
            if let Some(result) = encoder.finished() {
                result?;
                anyhow::bail!("Audience capture stopped")
            }
        } else if self.publisher.ready() {
            self.encoder = Some(self.source.attach(&self.publisher, cx)?);
        }
        Ok(false)
    }
}
impl Drop for Session {
    fn drop(&mut self) {
        self.stop();
    }
}
struct Review {
    source: Source,
    target: Target,
}
pub(super) struct Panel {
    protocol: Protocol,
    server: Field,
    key: Field,
    index: usize,
    fps: u32,
    bitrate: u32,
    mic: Option<Permission>,
    review: Option<Review>,
    session: Option<Session>,
    grant: Option<Grant<bool>>,
    message: String,
}
fn secret(w: &mut Window, cx: &mut Context<Desk>) -> Field {
    cx.new(|cx| {
        InputState::new(w, cx)
            .masked(true)
            .placeholder("Stream key or bearer token")
    })
}
impl Panel {
    pub fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self {
            protocol: Protocol::Rtmp,
            server: Protocol::Rtmp.endpoint(w, cx),
            key: secret(w, cx),
            index: 0,
            fps: 25,
            bitrate: 4_000_000,
            mic: None,
            review: None,
            session: None,
            grant: None,
            message: String::new(),
        }
    }
    fn clear(&mut self) {
        self.review = None;
        self.mic = None;
        self.grant = None;
    }
    pub fn stop(&mut self) {
        self.clear();
        if let Some(active) = &mut self.session {
            active.stop()
        }
    }
    fn source(&self) -> Option<&Source> {
        self.session
            .as_ref()
            .map(|s| &s.source)
            .or_else(|| self.review.as_ref().map(|r| &r.source))
    }
}

#[derive(Debug, PartialEq)]
pub(crate) struct Request {
    protocol: Protocol,
    start: bool,
    id: Option<String>,
}
impl Request {
    pub(crate) fn parse(value: &V) -> Result<Self> {
        ensure!(
            value
                .as_object()
                .is_some_and(|obj| obj.keys().all(|k| matches!(k.as_str(), "action" | "id"))),
            "Review the destination on the desk"
        );
        let (protocol, start) = match value["action"].as_str() {
            Some("start_rtmp_stream") => (Protocol::Rtmp, true),
            Some("stop_rtmp_stream") => (Protocol::Rtmp, false),
            Some("start_webrtc_stream") => (Protocol::Whip, true),
            Some("stop_webrtc_stream") => (Protocol::Whip, false),
            _ => anyhow::bail!("Unsupported streaming command"),
        };
        let id = value
            .get("id")
            .map(|v| {
                v.as_str()
                    .filter(|s| !s.is_empty() && s.len() <= 128 && !s.contains(char::is_control))
                    .map(str::to_owned)
                    .context("Invalid output ID")
            })
            .transpose()?;
        Ok(Self {
            protocol,
            start,
            id,
        })
    }
}
impl Desk {
    fn start_rtmp(&mut self, cx: &mut Context<Self>) -> Result<()> {
        ensure!(cfg!(windows), "Live encoding requires Windows");
        ensure!(
            !self.locked && self.page == "RTMP" && self.rtmp.session.is_none(),
            "Unlock the desk and review this output"
        );
        let review = self.rtmp.review.take().context("Review the stream first")?;
        self.rtmp.clear();
        let source = review.source;
        ensure!(
            source.current(self, cx)
                && (source.mic.is_none() || source.mic == self.microphone.mp4_input()),
            "Output or input changed. Review again."
        );
        let server = review.target.server();
        let publisher = send::Worker::connect(review.target, &source)?;
        self.rtmp.session = Some(Session {
            source,
            server,
            publisher,
            encoder: None,
            sent: 0,
            stopping: false,
        });
        self.rtmp.message.clear();
        Ok(())
    }
    pub(crate) fn api_rtmp(
        &mut self,
        request: Request,
        queued: Instant,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let grant = self
            .rtmp
            .grant
            .take()
            .context("Approve this streaming control locally first")?;
        let start = grant.redeem(
            self.recording_generation()
                .context("Unlock the desk and enable the API")?,
            queued,
            Instant::now(),
        )?;
        ensure!(
            self.page == "RTMP" && start == request.start,
            "Approve this streaming operation first"
        );
        let source = self.rtmp.source().context("Review this stream again")?;
        ensure!(
            source.protocol == request.protocol,
            "Wrong streaming protocol"
        );
        if let Some(id) = request.id {
            ensure!(
                self.displays.route_state(&id)?.0 == source.index,
                "Wrong audience output"
            )
        }
        if start {
            self.start_rtmp(cx)
        } else {
            ensure!(
                self.rtmp.session.as_ref().is_some_and(|a| !a.stopping),
                "No active stream"
            );
            self.rtmp.stop();
            Ok(())
        }
    }
    pub(crate) fn guard_rtmp(&mut self, cx: &App) -> bool {
        let mut refresh = false;
        let reviewed = self.page == "RTMP" && !self.locked;
        if !reviewed
            || self.rtmp.review.as_ref().is_some_and(|r| {
                !r.source.current(self, cx)
                    || (r.source.mic.is_some() && r.source.mic != self.microphone.mp4_input())
            })
        {
            refresh = self.rtmp.review.is_some() || self.rtmp.grant.is_some();
            self.rtmp.clear();
        }
        if self
            .rtmp
            .grant
            .as_ref()
            .is_some_and(|g| !g.current(self.recording_generation(), Instant::now()))
        {
            self.rtmp.grant = None;
            refresh = true;
        }
        if self
            .rtmp
            .session
            .as_ref()
            .is_some_and(|s| !s.stopping && !s.source.current(self, cx))
        {
            self.rtmp.stop();
            self.rtmp.message = "Output or microphone lost".into();
            refresh = true;
        }
        refresh
    }
    pub(crate) fn tick_rtmp(&mut self, cx: &mut Context<Self>) -> bool {
        let refresh = self.guard_rtmp(cx);
        let Some(session) = self.rtmp.session.as_mut() else {
            return refresh;
        };
        match session.poll(cx) {
            Ok(false) => {
                let n = session.publisher.sent();
                let fps = u64::from(session.source.fps);
                let changed = (n != 0 && session.sent == 0) || session.sent / fps != n / fps;
                session.sent = n;
                refresh || changed
            }
            result => {
                self.rtmp.message = match result {
                    Err(e) => format!("Stream stopped • {e}"),
                    Ok(_) if self.rtmp.message.is_empty() => "Disconnected".into(),
                    _ => self.rtmp.message.clone(),
                };
                self.status = self.rtmp.message.clone();
                self.rtmp.grant = None;
                self.rtmp.session = None;
                true
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::{Protocol, Request};
    use serde_json::json;
    #[test]
    fn api_can_only_select_an_existing_route_and_direction() {
        for (action, start, protocol) in [
            ("start_rtmp_stream", true, Protocol::Rtmp),
            ("stop_rtmp_stream", false, Protocol::Rtmp),
            ("start_webrtc_stream", true, Protocol::Whip),
            ("stop_webrtc_stream", false, Protocol::Whip),
        ] {
            assert_eq!(
                Request::parse(&json!({"action":action,"id":"audience"})).unwrap(),
                Request {
                    protocol,
                    start,
                    id: Some("audience".into())
                }
            );
            assert_eq!(
                Request::parse(&json!({"action":action})).unwrap(),
                Request {
                    protocol,
                    start,
                    id: None
                }
            );
            for extra in ["url", "key", "streamKey", "mic", "bitrate", "fps", "value"] {
                assert!(Request::parse(&json!({"action":action,extra:"x"})).is_err());
            }
            assert!(Request::parse(&json!({"action":action,"id":null})).is_err());
        }
    }
}

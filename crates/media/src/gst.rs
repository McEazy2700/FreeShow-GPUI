use super::{Control, Endpoint, Frame, Status, output};
use anyhow::{Context, Result, ensure};
use gstreamer::{self as gst, ClockTime, MessageView, State, prelude::*};
use gstreamer_app::AppSink;
use std::sync::atomic::AtomicBool;

// Prefer persistent provider identifiers (e.g. a Pulse sink name). Numeric
// indices, descriptions and device order can point at different speakers
// after a hotplug. Providers without a stable identity remain default-only.
fn identity(props: &gst::StructureRef) -> Option<String> {
    let read = |key: &str| props.get::<&str>(key).ok().filter(|s| !s.trim().is_empty());
    let api = read("device.api").unwrap_or("gst");
    for key in [
        "node.name",
        "device.string",
        "device.name",
        "device.path",
        "object.path",
        "api.alsa.path",
    ] {
        if let Some(id) = read(key)
            && !id.bytes().all(|v| v.is_ascii_digit())
        {
            return Some(format!("gst:{}:{api}:{key}:{id}", api.len()));
        }
    }
    None
}

fn monitor() -> Result<gst::DeviceMonitor> {
    gst::init()?;
    let monitor = gst::DeviceMonitor::new();
    monitor
        .add_filter(Some("Audio/Sink"), None)
        .context("No GStreamer audio output provider is installed")?;
    Ok(monitor)
}

fn devices(monitor: &gst::DeviceMonitor) -> Vec<(Endpoint, gst::Device)> {
    let mut devices = Vec::new();
    for device in monitor.devices().iter().take(256) {
        let Some(id) = device.properties().and_then(|p| identity(&p)) else {
            continue;
        };
        if let Ok(info) = Endpoint::new(id, device.display_name().to_string()) {
            devices.push((info, device.clone()));
        }
    }
    devices
}

pub(super) fn outputs() -> Result<Vec<Endpoint>> {
    // An inactive monitor performs a one-shot probe without opening a stream.
    Ok(devices(&monitor()?).into_iter().map(|(d, _)| d).collect())
}

struct Watch {
    monitor: gst::DeviceMonitor,
    bus: gst::Bus,
    pin: Endpoint,
}
impl Watch {
    fn start(pin: &Endpoint) -> Result<Self> {
        let monitor = monitor()?;
        let bus = monitor.bus();
        monitor.start()?;
        Ok(Self {
            monitor,
            bus,
            pin: pin.clone(),
        })
    }
    fn check(&self) -> Result<()> {
        while let Some(message) = self.bus.pop() {
            if let MessageView::DeviceRemoved(removed) = message.view()
                && removed
                    .device()
                    .properties()
                    .and_then(|p| identity(&p))
                    .as_deref()
                    == Some(self.pin.id())
            {
                return Err(self.pin.failure("was disconnected").into());
            }
        }
        Ok(())
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.monitor.stop();
    }
}

pub(super) struct Backend {
    player: gst::Element,
    bus: gst::Bus,
    sink: Option<AppSink>,
    pub(super) time_frames: bool,
    pub(super) frame_ms: Option<u64>,
    watch: Option<Watch>,
}
impl Backend {
    pub fn open(
        uri: &str,
        video: bool,
        volume: u8,
        device: Option<&Endpoint>,
        cancelled: &AtomicBool,
    ) -> Result<Self> {
        gst::init()?;
        let player = gst::ElementFactory::make("playbin")
            .property("uri", uri)
            .property("mute", video)
            .property("volume", volume as f64 / 100.)
            .build()?;
        let watch = device
            .map(|pin| {
                Watch::start(pin).map_err(|_| pin.failure("cannot be monitored by GStreamer"))
            })
            .transpose()?;
        if let Some(watch) = &watch {
            let pin = &watch.pin;
            let endpoint = output::resolve(pin, Ok(devices(&watch.monitor)))?;
            let output = endpoint
                .create_element(None)
                .map_err(|_| pin.failure("could not be opened by GStreamer"))?;
            player.set_property("audio-sink", &output);
        }
        let sink = if video {
            let caps = gst::Caps::builder("video/x-raw")
                .field("format", "BGRA")
                .field("width", gst::IntRange::new(1, 1920))
                .field("height", gst::IntRange::new(1, 1080))
                .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
                .build();
            let sink = AppSink::builder()
                .caps(&caps)
                .max_buffers(1)
                .drop(true)
                .sync(true)
                .build();
            player.set_property("video-sink", &sink);
            Some(sink)
        } else {
            player.set_property("video-sink", gst::ElementFactory::make("fakesink").build()?);
            None
        };
        let bus = player.bus().context("Missing media bus")?;
        if let Some(watch) = &watch {
            watch.check()?;
        }
        let backend = Self {
            player,
            bus,
            sink,
            time_frames: false,
            frame_ms: None,
            watch,
        };
        output::before_play(cancelled)?;
        backend.player.set_state(State::Playing)?;
        Ok(backend)
    }
    pub fn control(&self, cmd: Control) -> Result<()> {
        match cmd {
            Control::Pause(paused) => {
                self.player.set_state(if paused {
                    State::Paused
                } else {
                    State::Playing
                })?;
            }
            Control::Volume(v) => self.player.set_property("volume", v as f64 / 100.),
            Control::Mute(m) => self.player.set_property("mute", m),
            Control::Repeat(_) => {}
            Control::Seek(ms) => self.player.seek_simple(
                gst::SeekFlags::FLUSH | gst::SeekFlags::ACCURATE,
                ClockTime::from_mseconds(ms),
            )?,
        }
        Ok(())
    }
    pub fn position(&self, state: &mut Status) {
        if let Some(pos) = self.player.query_position::<ClockTime>() {
            state.position_ms = pos.mseconds();
        }
        if let Some(d) = self.player.query_duration::<ClockTime>() {
            state.duration_ms = d.mseconds();
        }
    }
    pub fn tick(&mut self, state: &mut Status) -> Result<Option<Frame>> {
        if let Some(watch) = &self.watch {
            watch.check()?;
        }
        while let Some(message) = self.bus.pop() {
            match message.view() {
                MessageView::Error(e) => anyhow::bail!("Playback failed: {}", e.error()),
                MessageView::Eos(_) if state.repeat => self.control(Control::Seek(0))?,
                MessageView::Eos(_) => state.ended = true,
                _ => {}
            }
        }
        let Some(sample) = self.sink.as_ref().and_then(|s| {
            if state.paused {
                s.try_pull_preroll(ClockTime::ZERO)
            } else {
                s.try_pull_sample(ClockTime::ZERO)
            }
        }) else {
            return Ok(None);
        };
        let format = sample
            .caps()
            .and_then(|v| v.structure(0))
            .context("Unknown frame format")?;
        let width = format.get::<i32>("width")? as u32;
        let height = format.get::<i32>("height")? as u32;
        ensure!(
            (1..=1920).contains(&width) && (1..=1080).contains(&height),
            "Invalid dimensions"
        );
        let buffer = sample.buffer().context("No frame data")?;
        if self.time_frames {
            // Convert presentation timestamps through the segment so files
            // with a non-zero starting PTS and post-seek offsets work too.
            self.frame_ms = sample
                .segment()
                .and_then(|segment| segment.downcast_ref::<ClockTime>())
                .and_then(|segment| segment.to_stream_time(buffer.pts()))
                .map(|time| time.mseconds());
        }
        let map = buffer.map_readable()?;
        let len = (width * height * 4) as usize;
        ensure!(map.len() == len, "Unexpected BGRA frame size");
        Ok(Some(Frame {
            width,
            height,
            bgra: map.as_slice().to_vec(),
        }))
    }
}
impl Drop for Backend {
    fn drop(&mut self) {
        let _ = self.player.set_state(State::Null);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn output_identity_is_independent_of_label_and_session_index() {
        gst::init().unwrap();
        let mut p = gst::Structure::builder("properties")
            .field("device.description", "Headphones")
            .field("device.id", "2")
            .field("device.string", "2")
            .build();
        assert_eq!(identity(&p), None);
        p.set("device.api", "pulse");
        p.set("device.string", "alsa_output.usb.test");
        let old = identity(&p).unwrap();
        p.set("device.description", "Booth");
        p.set("device.id", "12");
        assert_eq!(identity(&p).as_deref(), Some(old.as_str()));
        p.set("device.api", "pipewire");
        assert_ne!(identity(&p).as_deref(), Some(old.as_str()));
    }
}

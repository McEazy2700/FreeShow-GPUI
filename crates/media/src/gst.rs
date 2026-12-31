use super::{Control, Frame, Status};
use anyhow::{Context, Result, ensure};
use gstreamer::{self as gst, ClockTime, MessageView, State, prelude::*};
use gstreamer_app::AppSink;

pub(super) struct Backend {
    player: gst::Element,
    bus: gst::Bus,
    sink: Option<AppSink>,
}
impl Backend {
    pub fn open(uri: &str, video: bool, volume: u8) -> Result<Self> {
        gst::init()?;
        let player = gst::ElementFactory::make("playbin")
            .property("uri", uri)
            .property("mute", video)
            .property("volume", volume as f64 / 100.)
            .build()?;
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
        let backend = Self { player, bus, sink };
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
        while let Some(message) = self.bus.pop() {
            match message.view() {
                MessageView::Error(e) => anyhow::bail!("Playback failed: {}", e.error()),
                MessageView::Eos(_) if state.repeat => self.control(Control::Seek(0))?,
                MessageView::Eos(_) => state.ended = true,
                _ => {}
            }
        }
        let Some(sample) = self
            .sink
            .as_ref()
            .and_then(|s| s.try_pull_sample(ClockTime::ZERO))
        else {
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
        let map = sample.buffer().context("No frame data")?.map_readable()?;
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

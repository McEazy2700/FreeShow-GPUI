use super::{Device, Frame};
use anyhow::{Context, Result, ensure};
use gstreamer::{self as gst, ClockTime, MessageView, State, prelude::*};
use gstreamer_app::AppSink;
use std::path::Path;

pub(super) fn devices() -> Result<Vec<Device>> {
    let root = Path::new("/sys/class/video4linux");
    if !root.is_dir() {
        return Ok(Vec::new());
    }
    let mut result = vec![];
    for entry in root.read_dir()?.flatten() {
        let key = entry.file_name().to_string_lossy().to_string();
        if !key
            .strip_prefix("video")
            .is_some_and(|n| n.parse::<u32>().is_ok())
        {
            continue;
        }
        let id = format!("/dev/{key}");
        if !Path::new(&id).exists() {
            continue;
        }
        let name = std::fs::read_to_string(entry.path().join("name")).unwrap_or_default();
        result.push(Device {
            name: format!("{} ({key})", name.trim()),
            id,
        });
        if result.len() == 64 {
            break;
        }
    }
    result.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(result)
}

pub(super) struct Backend {
    pipeline: gst::Pipeline,
    sink: AppSink,
    bus: gst::Bus,
}
impl Backend {
    pub fn open(device: &Device) -> Result<Self> {
        ensure!(
            devices()?
                .iter()
                .any(|d| d.id == device.id && d.name == device.name),
            "Camera disconnected. Scan again."
        );
        gst::init()?;
        let source = gst::ElementFactory::make("v4l2src")
            .property("device", &device.id)
            .build()?;
        Self::pipeline(source)
    }
    fn pipeline(source: gst::Element) -> Result<Self> {
        let pipeline = gst::Pipeline::new();
        let decode = gst::ElementFactory::make("decodebin").build()?;
        let convert = gst::ElementFactory::make("videoconvert").build()?;
        let scale = gst::ElementFactory::make("videoscale")
            .property("add-borders", true)
            .build()?;
        let caps = gst::Caps::builder("video/x-raw")
            .field("format", "BGRA")
            .field("width", 1280i32)
            .field("height", 720i32)
            .field("pixel-aspect-ratio", gst::Fraction::new(1, 1))
            .build();
        let sink = AppSink::builder()
            .caps(&caps)
            .max_buffers(1)
            .drop(true)
            .sync(false)
            .build();
        pipeline.add_many([&source, &decode, &convert, &scale, sink.upcast_ref()])?;
        source.link(&decode)?;
        let pad = convert
            .static_pad("sink")
            .context("Missing converter input")?;
        decode.connect_pad_added(move |_, src| {
            if !pad.is_linked()
                && src
                    .current_caps()
                    .and_then(|caps| caps.structure(0).map(|c| c.name() == "video/x-raw"))
                    .unwrap_or(false)
            {
                let _ = src.link(&pad);
            }
        });
        gst::Element::link_many([&convert, &scale, sink.upcast_ref()])?;
        let bus = pipeline.bus().context("Missing capture bus")?;
        let backend = Self {
            pipeline,
            sink,
            bus,
        };
        backend.pipeline.set_state(State::Playing)?;
        Ok(backend)
    }
    pub fn poll(&mut self) -> Result<Option<Frame>> {
        for _ in 0..64 {
            let Some(m) = self.bus.pop() else {
                break;
            };
            match m.view() {
                MessageView::Error(e) => anyhow::bail!("Camera failed: {}", e.error()),
                MessageView::Eos(_) => anyhow::bail!("Camera disconnected"),
                _ => {}
            }
        }
        let Some(sample) = self.sink.try_pull_sample(ClockTime::ZERO) else {
            return Ok(None);
        };
        let map = sample
            .buffer()
            .context("Camera returned no image")?
            .map_readable()?;
        ensure!(map.len() == 1280 * 720 * 4, "Unsupported camera stride");
        Ok(Some(Frame {
            width: 1280,
            height: 720,
            bgra: map.as_slice().to_vec(),
        }))
    }
}
impl Drop for Backend {
    fn drop(&mut self) {
        let _ = self.pipeline.set_state(State::Null);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn synthetic_color_bars_reach_the_native_appsink() {
        gst::init().unwrap();
        let source = gst::ElementFactory::make("videotestsrc")
            .property("is-live", true)
            .build()
            .unwrap();
        let mut backend = Backend::pipeline(source).unwrap();
        let start = std::time::Instant::now();
        while start.elapsed() < std::time::Duration::from_secs(5) {
            if let Some(frame) = backend.poll().unwrap() {
                assert_eq!((frame.width, frame.height), (1280, 720));
                assert_eq!(frame.bgra.len(), 1280 * 720 * 4);
                assert_ne!(frame.bgra[..4], frame.bgra[1100 * 4..1100 * 4 + 4]);
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        panic!("No synthetic test frame");
    }
}

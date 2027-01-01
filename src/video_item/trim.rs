//! FreeShow stores trim in seconds. Apply boundaries to timestamped frames,
//! never to a UI timer. An out-of-range frame never reaches the filter cache.
use crate::{V, filters, video};
use anyhow::{Context, Result, ensure};
use freeshow_media::{Control, Status};
use gpui::RenderImage;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Clip {
    pub start: u64,
    pub end: Option<u64>,
}

impl Clip {
    pub fn read(item: &V) -> Result<Option<Self>> {
        let ms = |key: &str| -> Result<u64> {
            let value = &item[key];
            if value.is_null() {
                return Ok(0);
            }
            let sec = value
                .as_f64()
                .or_else(|| value.as_str()?.trim().parse().ok())
                .context("Invalid trim time")?;
            ensure!((0.0..=604800.).contains(&sec), "Invalid trim time");
            let ms = (sec * 1000.).round() as u64;
            ensure!(sec == 0. || ms != 0, "Trim needs millisecond precision");
            Ok(ms)
        };
        let start = ms("fromTime")?;
        let end = ms("toTime")?;
        ensure!(end == 0 || end > start, "End must follow start");
        Ok((start != 0 || end != 0).then_some(Self {
            start,
            end: (end != 0).then_some(end),
        }))
    }
    pub fn label(self) -> String {
        let seconds = |ms| format!("{:.3}s", ms as f64 / 1000.);
        format!(
            "{} – {} • ",
            seconds(self.start),
            self.end.map(seconds).unwrap_or_else(|| "end".into())
        )
    }
    fn includes(self, ms: u64) -> bool {
        ms >= self.start && self.end.is_none_or(|end| ms < end)
    }
}

#[derive(Debug, PartialEq, Copy, Clone)]
enum Phase {
    Loading,
    Seeking,
    Playing,
    Ended,
}
pub(super) struct Transport {
    clip: Clip,
    phase: Phase,
    since: Instant,
    filter: filters::Video,
    seen: bool,
}

impl Transport {
    pub fn new(clip: Clip) -> Self {
        Self {
            clip,
            phase: Phase::Loading,
            since: Instant::now(),
            filter: Default::default(),
            seen: false,
        }
    }
    pub fn done(&self) -> bool {
        self.phase == Phase::Ended
    }
    pub fn controlled(&self) -> bool {
        matches!(self.phase, Phase::Seeking | Phase::Ended)
    }
    pub fn resume(&mut self) {
        self.since = Instant::now();
    }
    pub fn restart(&mut self, d: &video::Decoder) -> Result<()> {
        // A seek before the platform has opened the file can fail. Loading
        // already goes to the requested start as soon as duration is known.
        if self.phase == Phase::Loading {
            return Ok(());
        }
        d.0.control(Control::Pause(true))?;
        d.0.control(Control::Seek(self.clip.start))?;
        self.phase = Phase::Seeking;
        self.since = Instant::now();
        self.seen = false;
        Ok(())
    }
    fn check_duration(&self, status: Status) -> Result<()> {
        ensure!(
            status.duration_ms == 0 || self.clip.start < status.duration_ms,
            "Video trim begins past the end of the file"
        );
        Ok(())
    }
    pub fn poll(
        &mut self,
        d: &video::Decoder,
        source: &super::Source,
    ) -> Result<Option<Arc<RenderImage>>> {
        let incoming = d.0.poll_timed()?;
        let status = d.0.status();
        if self.done() {
            return Ok(self.filter.next(None, source.filter.as_ref()));
        }
        self.check_duration(status)?;
        ensure!(
            self.seen || self.since.elapsed() < Duration::from_secs(15),
            "Video could not seek to the selected range"
        );
        if self.phase == Phase::Loading {
            if status.duration_ms == 0 {
                return Ok(None);
            }
            self.phase = Phase::Playing;
            if self.clip.start != 0 || status.ended {
                self.restart(d)?;
                return Ok(None);
            }
        }
        let marked = incoming.and_then(|(frame, t)| Some((frame, t?)));
        if self.phase == Phase::Seeking {
            // The player invalidates samples already in flight at seek time.
            // Keep the decoder paused until it has provided a new preroll.
            if marked.is_none() {
                return Ok(None);
            }
            self.phase = Phase::Playing;
            d.0.control(Control::Pause(false))?;
        }
        let at_end = status.ended
            || self.clip.end.is_some_and(|e| {
                status.position_ms >= e || marked.as_ref().is_some_and(|(_, ms)| *ms >= e)
            });
        let frame = if let Some((frame, ms)) = marked
            && self.clip.includes(ms)
        {
            let image = image::RgbaImage::from_raw(frame.width, frame.height, frame.bgra)
                .context("Invalid video frame")?;
            self.seen = true;
            Some(Arc::new(RenderImage::new([image::Frame::new(image)])))
        } else {
            None
        };
        let visible = self.filter.next(frame, source.filter.as_ref());
        if at_end {
            ensure!(
                self.seen,
                "No video frame inside this trim. Widen the interval"
            );
            if source.repeat {
                self.restart(d)?;
            } else {
                d.0.control(Control::Pause(true))?;
                self.phase = Phase::Ended;
            }
        }
        Ok(visible)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn seconds_to_ms_ranges_exclude_end_and_zero_end_means_until_eof() {
        assert_eq!(
            Clip::read(&json!({"fromTime":0,"toTime":"0"})).unwrap(),
            None
        );
        let clip = Clip::read(&json!({"fromTime":" 1.125 ","toTime":2.25}))
            .unwrap()
            .unwrap();
        assert!(!clip.includes(1124));
        assert!(clip.includes(1125) && clip.includes(2249));
        assert!(!clip.includes(2250));
        assert_eq!(clip.label(), "1.125s – 2.250s • ");
        let clip = Clip::read(&json!({"fromTime":0.1234,"toTime":0}))
            .unwrap()
            .unwrap();
        assert!(clip.includes(123) && clip.includes(u64::MAX));
        assert!(
            Transport::new(clip)
                .check_duration(Status {
                    duration_ms: 123,
                    ..Default::default()
                })
                .is_err()
        );
        assert!(
            Transport::new(clip)
                .check_duration(Status {
                    duration_ms: 124,
                    ..Default::default()
                })
                .is_ok()
        );
    }

    #[test]
    fn malformed_trim_never_reverts_to_untrimmed_video() {
        for bad in [
            json!(-1),
            json!("NaN"),
            json!(1e30),
            json!("abc"),
            json!(""),
            json!(true),
            json!(0.0001),
        ] {
            for field in ["fromTime", "toTime"] {
                assert!(Clip::read(&json!({(field):bad})).is_err());
            }
        }
        for end in [0.1, 1.125, 1.1251] {
            assert!(Clip::read(&json!({"fromTime":1.125,"toTime":end})).is_err());
        }
    }
}

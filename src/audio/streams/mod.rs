//! Only operator-entered, immutable, session-local stream addresses.
//! Controllers receive an opaque, one-time grant and cannot edit the URL.
mod client;
mod view;
use super::*;
use crate::recording::Grant;
use anyhow::Context as _;
use client::Link;
use freeshow_media::{Endpoint, Player as Engine};
use zeroize::Zeroizing;

#[derive(Debug, PartialEq)]
pub(crate) struct StreamRequest(String);
impl StreamRequest {
    pub(crate) fn parse(v: &V) -> Result<Self> {
        ensure!(
            v["action"] == "start_audio_stream" && v.as_object().is_some_and(|o| o.len() == 2),
            "Use an approved stream ID only"
        );
        let id = v["id"]
            .as_str()
            .filter(|s| s.len() == 32 && s.bytes().all(|c| c.is_ascii_hexdigit()))
            .context("Choose an approved stream")?;
        Ok(Self(id.to_owned()))
    }
}
struct Station {
    name: String,
    link: Link,
}
struct Review {
    station: Arc<Station>,
    route: Option<Endpoint>,
    volume: u8,
    token: Option<String>,
    time: Grant<()>,
}
impl Review {
    fn approve(&mut self, generation: u64) {
        self.token = Some(id());
        self.time = Grant::new(generation, ());
    }
    fn authorize(
        self,
        generation: u64,
        request: Option<(StreamRequest, Instant)>,
        now: Instant,
    ) -> Result<(Arc<Station>, Option<Endpoint>, u8)> {
        ensure!(
            self.time.current(Some(generation), now),
            "Review the stream again"
        );
        if let Some((request, queued)) = request {
            ensure!(
                self.token.as_ref() == Some(&request.0),
                "Invalid stream permission"
            );
            self.time.redeem(generation, queued, now)?;
        }
        Ok((self.station, self.route, self.volume))
    }
}
struct Entry {
    name: Field,
    address: Field,
}
pub(super) struct Panel {
    stations: Vec<Arc<Station>>,
    entry: Option<Entry>,
    review: Option<Review>,
    volume: u8,
    playing: Option<String>,
    error: String,
    paint: Instant,
}
impl Default for Panel {
    fn default() -> Self {
        Self {
            stations: vec![],
            entry: None,
            review: None,
            volume: 30,
            playing: None,
            error: String::new(),
            paint: Instant::now(),
        }
    }
}
impl Panel {
    fn add(&mut self, name: &str, raw: &str) -> Result<()> {
        let name = name.trim();
        ensure!(
            !name.is_empty() && name.len() <= 80 && !name.chars().any(char::is_control),
            "Enter a short stream name"
        );
        ensure!(
            self.stations.len() < 32,
            "This session already has 32 streams"
        );
        let link = Link::parse(raw)?;
        ensure!(
            self.stations
                .iter()
                .all(|s| !s.link.same(&link) && !s.name.eq_ignore_ascii_case(name)),
            "Duplicate stream name or address"
        );
        self.stations.push(Arc::new(Station {
            name: name.to_owned(),
            link,
        }));
        self.stations.sort_by_cached_key(|s| s.name.to_lowercase());
        Ok(())
    }
    fn reset(&mut self) {
        self.review = None;
        self.entry = None;
    }
    fn reviewing(&self, generation: u64, route: &Option<Endpoint>) -> bool {
        self.review.as_ref().is_some_and(|r| {
            r.time.current(Some(generation), Instant::now())
                && r.volume == self.volume
                && r.route.as_ref() == route.as_ref()
                && self.stations.iter().any(|s| Arc::ptr_eq(s, &r.station))
        })
    }
}

#[derive(Debug, Clone, Copy)]
enum StreamButton {
    Add,
    Save,
    Cancel,
    Remove(usize),
    Review(usize),
    Allow,
    Play,
    Stop,
    Adjust(i16),
}
impl Desk {
    fn streaming(&self) -> bool {
        self.player.0.as_ref().is_some_and(Engine::streaming)
    }
    fn stream_ready(&self) -> bool {
        !self.locked
            && self.page == "Streams"
            && self.player.0.is_none()
            && (!self.advance_on_end || self.wait_for_video)
            && self.timeline.project_api_idle()
    }
    fn stream_review_current(&self) -> bool {
        self.stream_ready()
            && self
                .routing
                .audio()
                .is_ok_and(|route| self.audio.streams.reviewing(self.api_generation(), &route))
    }
    pub(crate) fn stream_guard(&mut self) -> bool {
        let mut dirty = false;
        if self.audio.streams.review.is_some() && !self.stream_review_current() {
            self.audio.streams.review = None;
            dirty = true;
        }
        if self.page != "Streams" || self.locked {
            self.audio.streams.reset();
            self.audio.streams.error.clear();
        }
        if self.audio.streams.playing.is_some() && !self.streaming() {
            self.audio.streams.playing = None;
            dirty = true;
        }
        dirty
    }
    pub(super) fn tick_stream(&mut self, cx: &mut Context<Self>) {
        let dirty = self.stream_guard();
        if dirty
            || self.page == "Streams"
                && self.streaming()
                && self.audio.streams.paint.elapsed() >= Duration::from_millis(200)
        {
            self.audio.streams.paint = Instant::now();
            cx.notify();
        }
    }
    pub(crate) fn stream_permissions(&self) -> V {
        if self.api_running()
            && self.stream_review_current()
            && let Some(token) = self
                .audio
                .streams
                .review
                .as_ref()
                .and_then(|r| r.token.as_ref())
        {
            return json!([{"id":token,"action":"start_audio_stream"}]);
        }
        json!([])
    }
    pub(crate) fn api_stream(
        &mut self,
        req: StreamRequest,
        queued: Instant,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        ensure!(self.api_running(), "API unavailable");
        cx.notify();
        self.start_stream(Some((req, queued)))
    }
    fn start_stream(&mut self, request: Option<(StreamRequest, Instant)>) -> Result<()> {
        ensure!(
            self.stream_review_current(),
            "Review an idle audio output and stream first"
        );
        let review = self
            .audio
            .streams
            .review
            .take()
            .context("Review a stream")?;
        let (station, route, volume) =
            review.authorize(self.api_generation(), request, Instant::now())?;
        let name = station.name.clone();
        let player = Engine::stream_on(volume, route, move |out| station.link.play(out))?;
        self.player.0 = Some(player);
        self.player.2 = None;
        self.audio.streams.playing = Some(name);
        Ok(())
    }
    fn stream_command(
        &mut self,
        action: StreamButton,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        self.audio.streams.error.clear();
        if matches!(action, StreamButton::Stop) {
            if self.streaming() {
                self.player.0 = None;
                self.player.2 = None;
                self.audio.streams.playing = None;
            }
            return Ok(());
        }
        ensure!(
            !self.locked && self.page == "Streams",
            "Unlock and open Audio streams"
        );
        match action {
            StreamButton::Add => {
                self.audio.streams.reset();
                self.audio.streams.entry = Some(Entry {
                    name: field("", "Stream name", 1, w, cx),
                    address: cx.new(|cx| {
                        InputState::new(w, cx)
                            .placeholder("https://…")
                            .masked(true)
                            .validate(|text, _| text.len() <= client::LIMIT)
                    }),
                });
            }
            StreamButton::Save => {
                let p = &mut self.audio.streams;
                let entry = p.entry.as_ref().context("Choose Add stream first")?;
                let name = value(&entry.name, cx);
                let raw = Zeroizing::new(value(&entry.address, cx));
                p.add(&name, &raw)?;
                p.reset();
            }
            StreamButton::Cancel => self.audio.streams.reset(),
            StreamButton::Remove(i) => {
                let p = &mut self.audio.streams;
                p.reset();
                ensure!(i < p.stations.len(), "Unknown stream");
                p.stations.remove(i);
            }
            StreamButton::Adjust(change) => {
                let p = &mut self.audio.streams;
                p.review = None;
                p.volume = (p.volume as i16 + change).clamp(0, 100) as u8;
            }
            StreamButton::Review(i) => {
                ensure!(
                    self.stream_ready(),
                    "Stop Main audio and automatic audio advance before connecting"
                );
                let route = self.routing.audio()?;
                let generation = self.api_generation();
                let p = &mut self.audio.streams;
                p.reset();
                let station = p.stations.get(i).context("Select a stream")?.clone();
                p.review = Some(Review {
                    station,
                    route,
                    volume: p.volume,
                    token: None,
                    time: Grant::new(generation, ()),
                });
            }
            StreamButton::Allow => {
                ensure!(
                    self.stream_review_current() && self.api_running(),
                    "Review the output while the API is running"
                );
                let generation = self.api_generation();
                let r = self
                    .audio
                    .streams
                    .review
                    .as_mut()
                    .context("Review a stream")?;
                ensure!(r.token.is_none(), "Stream is already approved");
                r.approve(generation);
            }
            StreamButton::Play => self.start_stream(None)?,
            StreamButton::Stop => unreachable!(),
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{Endpoint, Grant, Panel, Review, StreamRequest};
    use serde_json::json;
    use std::time::{Duration, Instant};

    fn reviewed() -> Panel {
        let mut p = Panel::default();
        p.add("Booth", "https://audio.example.invalid/path?key=hidden")
            .unwrap();
        p.review = Some(Review {
            station: p.stations[0].clone(),
            route: None,
            volume: p.volume,
            token: None,
            time: Grant::new(5, ()),
        });
        p
    }
    #[test]
    fn one_time_permission_pins_station_output_starting_gain_and_session() {
        let mut p = reviewed();
        assert!(p.reviewing(5, &None));
        assert!(!p.reviewing(6, &None));
        assert!(!p.reviewing(5, &Some(Endpoint::new("1".into(), "House".into()).unwrap())));
        p.volume = 80;
        assert!(!p.reviewing(5, &None));
        p.volume = 30;
        p.stations.clear();
        p.add("Booth", "https://audio.example.invalid/path?key=hidden")
            .unwrap();
        assert!(!p.reviewing(5, &None));
        let mut p = reviewed();
        let mut review = p.review.take().unwrap();
        let earlier = Instant::now();
        review.approve(5);
        let request = StreamRequest(review.token.clone().unwrap());
        assert!(
            review
                .authorize(5, Some((request, earlier)), Instant::now())
                .is_err()
        );
        let mut p = reviewed();
        let mut review = p.review.take().unwrap();
        review.approve(5);
        let token = review.token.clone().unwrap();
        let request =
            StreamRequest::parse(&json!({"action":"start_audio_stream","id":token})).unwrap();
        let t = Instant::now() + Duration::from_secs(1);
        let (station, route, volume) = review.authorize(5, Some((request, t)), t).unwrap();
        assert_eq!(station.name, "Booth");
        assert_eq!(route, None);
        assert_eq!(volume, 30);
        assert!(!p.reviewing(5, &None));
        let mut p = reviewed();
        p.reset();
        assert!(!p.reviewing(5, &None));
    }
    #[test]
    fn stream_selector_never_accepts_a_saved_url_or_implicit_defaults() {
        for id in [
            json!(null),
            json!(3),
            json!(""),
            json!("main"),
            json!({"id":"123"}),
            json!("https://audio.example.invalid/test.mp3"),
        ] {
            assert!(StreamRequest::parse(&json!({"action":"start_audio_stream","id":id})).is_err());
        }
        for (approve, generation, age) in [(false, 5, 1), (true, 6, 1), (true, 5, 31)] {
            let mut review = reviewed().review.unwrap();
            if approve {
                review.approve(5);
            }
            let t = Instant::now() + Duration::from_secs(age);
            let req = StreamRequest(review.token.clone().unwrap_or_else(crate::show::id));
            assert!(review.authorize(generation, Some((req, t)), t).is_err());
        }
        let mut p = reviewed();
        assert!(
            p.add("booth", "https://audio.example.invalid/other")
                .is_err()
        );
        assert!(
            p.add("Other", "https://AUDIO.example.invalid/path?key=hidden")
                .is_err()
        );
        assert!(
            p.add("Line\nbreak", "https://audio.example.invalid/other")
                .is_err()
        );
    }
}

#[cfg(test)]
impl Desk {
    // A disconnected rehearsal. The generated name and URL never leave the
    // form and in-memory allowlist. This exercise never executes Play.
    pub(super) fn exercise_stream_reviews(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        use self::StreamButton::{Add, Remove, Review, Save};
        self.handle(Page("Streams"), w, cx);
        self.stream_command(Add, w, cx).unwrap();
        let entry = self.audio.streams.entry.as_ref().unwrap();
        entry
            .name
            .update(cx, |f, cx| f.set_value("Synthetic room", w, cx));
        entry.address.update(cx, |f, cx| {
            f.set_value("https://audio.example.invalid/live?test=synthetic", w, cx)
        });
        self.stream_command(Save, w, cx).unwrap();
        assert!(self.audio.streams.entry.is_none());
        assert_eq!(self.audio.streams.stations.len(), 1);
        self.stream_command(Review(0), w, cx).unwrap();
        assert!(self.stream_review_current() && !self.streaming());
        assert_eq!(self.stream_permissions(), json!([]));
        let _ = self.streams_panel(div(), cx);
        self.handle(Lock, w, cx);
        assert!(self.audio.streams.review.is_none());
        assert!(self.stream_command(Review(0), w, cx).is_err());
        self.handle(Lock, w, cx);
        self.stream_command(Review(0), w, cx).unwrap();
        self.handle(Page("Show"), w, cx);
        assert!(self.audio.streams.review.is_none());
        self.handle(Page("Streams"), w, cx);
        self.stream_command(Remove(0), w, cx).unwrap();
        assert!(self.audio.streams.stations.is_empty() && !self.streaming());
        self.handle(Page("Show"), w, cx);
    }
}

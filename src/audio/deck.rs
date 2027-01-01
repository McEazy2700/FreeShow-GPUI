//! Two independent sequential decks. Each owns at most one current voice
//! and one outgoing voice. Media positions drive cue points and natural fades.
//! The supplied monotonic clock drives manual fades and startup watchdogs.
use super::model::{Cue, Playlist};
use anyhow::{Result, ensure};
use freeshow_media::{Control, Endpoint, OutputUnavailable, Player, Status};
use std::path::Path;

pub(super) trait Stream: Sized {
    fn start(path: &Path, level: u8, output: Option<Endpoint>) -> Result<Self>;
    fn sample(&self) -> Result<Status>;
    fn command(&self, c: Control) -> Result<()>;
}
impl Stream for Player {
    fn start(path: &Path, level: u8, output: Option<Endpoint>) -> Result<Self> {
        ensure!(
            crate::show::local_file(path)
                && matches!(
                    crate::show::ext(path).as_str(),
                    "mp3" | "wav" | "wma" | "m4a" | "aac" | "flac" | "ogg"
                ),
            "Choose local audio"
        );
        Player::open_audio_on(path, level, output)
    }
    fn command(&self, c: Control) -> Result<()> {
        self.control(c)
    }
    fn sample(&self) -> Result<Status> {
        self.poll()?;
        Ok(self.status())
    }
}

#[derive(Debug)]
struct Order {
    indices: Vec<usize>,
    at: usize,
    rng: u64,
}
impl Order {
    fn new(n: usize, first: usize, shuffle: bool, seed: u64) -> Self {
        let mut order = Self {
            indices: (0..n).collect(),
            at: first,
            rng: seed.max(1),
        };
        if shuffle {
            order.shuffle();
            let slot = order.indices.iter().position(|&i| i == first).unwrap();
            order.indices.swap(slot, 0);
            order.at = 0;
        }
        order
    }
    fn shuffle(&mut self) {
        for i in (1..self.indices.len()).rev() {
            self.rng ^= self.rng << 13;
            self.rng ^= self.rng >> 7;
            self.rng ^= self.rng << 17;
            self.indices.swap(i, self.rng as usize % (i + 1));
        }
    }
    fn current(&self) -> usize {
        self.indices[self.at]
    }
    fn has_next(&self, list: &Playlist) -> bool {
        self.at + 1 < self.indices.len() || list.looping
    }
    fn step(&mut self, list: &Playlist, back: bool) -> bool {
        let n = self.indices.len();
        if back {
            if self.at > 0 {
                self.at -= 1;
            } else if list.looping {
                self.at = n - 1;
            } else {
                return false;
            }
        } else if self.at + 1 < n {
            self.at += 1;
        } else if list.looping {
            let last = self.current();
            self.at = 0;
            if list.mode == "shuffle" && n > 1 {
                self.shuffle();
                if self.indices[0] == last {
                    self.indices.swap(0, 1);
                }
            }
        } else {
            return false;
        }
        true
    }
}

struct Voice<T> {
    stream: T,
    cue: Cue,
    cross: u64,
    level: u8,
    seek: Option<(u64, bool)>,
    requested: u64,
    position: u64,
    end: Option<u64>,
}
impl<T: Stream> Voice<T> {
    fn start(
        list: &Playlist,
        i: usize,
        cross: u64,
        now: u64,
        muted: bool,
        output: Option<Endpoint>,
    ) -> Result<Self> {
        let cue = list.gpui_cues[i].clone();
        let level = if cue.start_ms > 0 || muted {
            0
        } else {
            cue.gain(list.level(), 0, cue.end_ms, cross)
        };
        let processed = cue
            .effects
            .as_ref()
            .filter(|fx| !fx.bypass)
            .map(|fx| fx.path(&crate::home()))
            .transpose()?;
        if let Some(stamps) = &list.reviewed {
            let stamp = stamps
                .get(i)
                .ok_or_else(|| anyhow::anyhow!("Unreviewed cue"))?;
            stamp.verify_track(processed.as_deref().unwrap_or(&list.songs[i]))?;
        } else if list
            .extra
            .get(super::interchange::REVIEWED)
            .and_then(serde_json::Value::as_bool)
            == Some(true)
        {
            super::interchange::check_track(processed.as_deref().unwrap_or(&list.songs[i]))?;
        }
        // The selected audio route, transitions and cue points remain identical.
        let stream = T::start(
            processed.as_deref().unwrap_or(&list.songs[i]),
            level,
            output,
        )?;
        Ok(Self {
            stream,
            cross,
            level,
            seek: (cue.start_ms > 0).then_some((cue.start_ms, false)),
            requested: now,
            position: cue.start_ms,
            end: cue.end_ms,
            cue,
        })
    }
    fn set_level(&mut self, v: u8) -> Result<()> {
        if self.level != v {
            self.stream.command(Control::Volume(v))?;
            self.level = v;
        }
        Ok(())
    }
    fn seek(&mut self, target: u64, now: u64) -> Result<()> {
        let target = target
            .max(self.cue.start_ms)
            .min(self.end.unwrap_or(u64::MAX).saturating_sub(1));
        self.set_level(0)?;
        self.seek = Some((target, false));
        self.requested = now;
        Ok(())
    }
    fn tick(&mut self, volume: u8, now: u64) -> Result<bool> {
        let s = self.stream.sample()?;
        self.end = self.cue.end(s.duration_ms);
        ensure!(
            self.end.is_none_or(|end| end > self.cue.start_ms),
            "Cue starts after the file ends"
        );
        if let Some((target, sent)) = self.seek {
            ensure!(
                now.saturating_sub(self.requested) < 10000,
                "Audio seek timed out"
            );
            if !sent {
                if s.duration_ms > 0 || s.position_ms > 0 {
                    self.stream.command(Control::Seek(target))?;
                    self.seek = Some((target, true));
                }
                return Ok(false);
            }
            if s.position_ms < target || s.position_ms.saturating_sub(target) > 1000 {
                return Ok(false);
            }
            self.seek = None;
        }
        if s.ended || self.end.is_some_and(|end| s.position_ms >= end) {
            return Ok(true);
        }
        self.position = s.position_ms;
        self.set_level(self.cue.gain(volume, self.position, self.end, self.cross))?;
        Ok(false)
    }
}
struct Tail<T> {
    voice: Voice<T>,
    start: u64,
    span: u64,
    initial: u8,
}
impl<T: Stream> Tail<T> {
    fn tick(&mut self, now: u64, volume: u8) -> Result<bool> {
        let elapsed = now.saturating_sub(self.start);
        if elapsed >= self.span || self.voice.stream.sample()?.ended {
            return Ok(true);
        }
        let cap = (self.initial as u64 * (self.span - elapsed) / self.span) as u8;
        self.voice.set_level(cap.min(volume))?;
        Ok(false)
    }
}

pub(super) struct Deck<T: Stream = Player> {
    pub id: String,
    pub list: Playlist,
    output: Option<Endpoint>,
    order: Order,
    main: Option<Voice<T>>,
    tail: Option<Tail<T>>,
    clock: u64,
    last: u64,
    pub paused: bool,
    pub muted: bool,
    pub notice: String,
    failures: usize,
}
impl<T: Stream> Deck<T> {
    pub fn play(
        id: String,
        mut list: Playlist,
        first: usize,
        now: u64,
        seed: u64,
        output: Option<Endpoint>,
        previous: Option<&mut Self>,
    ) -> Result<Self> {
        list.prepare()?;
        ensure!(first < list.songs.len(), "Choose a song");
        let order = Order::new(list.songs.len(), first, list.mode == "shuffle", seed);
        let mut s = Self {
            id,
            list,
            output,
            order,
            main: None,
            tail: None,
            clock: 0,
            last: now,
            paused: false,
            muted: previous.as_ref().is_some_and(|d| d.muted),
            failures: 0,
            notice: String::new(),
        };
        // Open the replacement first so a missing file cannot silence a live deck.
        let span = if previous
            .as_ref()
            .is_some_and(|d| !d.paused && d.main.is_some() && d.output == s.output)
        {
            s.list.cross_ms()
        } else {
            0
        };
        s.open(span, false)?;
        if span > 0
            && let Some(prior) = previous
        {
            prior.fade(span);
            s.tail = prior.tail.take();
            if let Some(tail) = &mut s.tail {
                tail.start = 0;
            }
        }
        Ok(s)
    }
    fn open(&mut self, cross: u64, back: bool) -> Result<()> {
        // A broken imported playlist must never spin on a looping entry.
        for _ in 0..self.list.songs.len().min(32) {
            match Voice::<T>::start(
                &self.list,
                self.order.current(),
                cross,
                self.clock,
                self.muted,
                self.output.clone(),
            ) {
                Ok(voice) => {
                    if self.muted {
                        voice.stream.command(Control::Mute(true))?;
                    }
                    self.main = Some(voice);
                    return Ok(());
                }
                Err(e) if e.is::<OutputUnavailable>() => return Err(e),
                Err(e) => {
                    self.notice = format!("Skipped {} • {e}", self.list.title(self.index()));
                    if !self.order.step(&self.list, back) {
                        break;
                    }
                }
            }
        }
        anyhow::bail!("{}", self.notice)
    }
    pub fn index(&self) -> usize {
        self.order.current()
    }
    pub fn position(&self) -> (u64, Option<u64>) {
        self.main
            .as_ref()
            .map_or((0, None), |v| (v.position, v.end))
    }
    pub fn volume(&self) -> u8 {
        self.list.level()
    }
    pub fn fade(&mut self, span: u64) {
        if span == 0 || self.paused {
            self.main = None;
            self.tail = None;
            return;
        }
        if let Some(voice) = self.main.take() {
            self.tail = Some(Tail {
                initial: voice.level,
                voice,
                start: self.clock,
                span,
            });
        }
    }
    pub fn step(&mut self, back: bool) -> Result<()> {
        if !self.order.step(&self.list, back) {
            self.fade(self.list.cross_ms());
            return Ok(());
        }
        let span = if self.paused { 0 } else { self.list.cross_ms() };
        self.fade(span);
        self.paused = false;
        self.open(span, back)
    }
    pub fn control(&mut self, c: Control) -> Result<()> {
        match c {
            Control::Seek(t) => {
                if let Some(main) = self.main.as_mut() {
                    self.tail = None;
                    main.seek(t, self.clock)?;
                }
            }
            Control::Volume(v) => {
                ensure!(v <= 100, "Invalid volume");
                self.list.volume = v as f64 / 100.;
                if let Some(main) = &mut self.main
                    && main.seek.is_none()
                {
                    main.set_level(main.cue.gain(v, main.position, main.end, main.cross))?;
                }
            }
            Control::Repeat(v) => self.list.looping = v,
            Control::Mute(_) | Control::Pause(_) => {
                if let Some(main) = &self.main {
                    main.stream.command(c)?;
                }
                if let Some(t) = &self.tail {
                    t.voice.stream.command(c)?;
                }
                match c {
                    Control::Pause(v) => self.paused = v,
                    Control::Mute(v) => self.muted = v,
                    _ => {}
                }
            }
        }
        Ok(())
    }
    pub fn tick(&mut self, now: u64, locked: bool) -> Result<bool> {
        let elapsed = now.saturating_sub(self.last);
        self.last = now;
        if self.paused {
            return Ok(self.main.is_some() || self.tail.is_some());
        }
        self.clock = self.clock.saturating_add(elapsed);
        let volume = self.volume();
        if let Some(tail) = &mut self.tail {
            match tail.tick(self.clock, volume) {
                Ok(false) => {}
                Ok(true) => self.tail = None,
                Err(e) => {
                    self.notice = e.to_string();
                    self.tail = None;
                }
            }
        }
        let Some(main) = &mut self.main else {
            return Ok(self.tail.is_some());
        };
        let auto = !locked && self.list.auto_next && self.order.has_next(&self.list);
        let done = match main.tick(volume, self.clock) {
            Ok(done) => {
                if done || main.position > main.cue.start_ms {
                    self.failures = 0;
                }
                done
            }
            // A routing failure affects the entire playlist. Do not try all
            // remaining files, or silently move to a different audio output.
            Err(e) if e.is::<OutputUnavailable>() => return Err(e),
            Err(e) => {
                self.failures += 1;
                if !auto || self.failures >= self.list.songs.len().min(32) {
                    return Err(e);
                }
                self.notice = format!("Skipped {} • {e}", self.list.title(self.order.current()));
                self.main = None;
                self.order.step(&self.list, false);
                self.open(0, false)?;
                return Ok(true);
            }
        };
        let span = self.list.cross_ms();
        let overlap = span > 0
            && self.tail.is_none()
            && main.seek.is_none()
            && main.end.is_some_and(|end| {
                let window = span.min((end - main.cue.start_ms) / 2);
                end.saturating_sub(main.position) <= window
            });
        if done {
            self.main = None;
            if auto {
                self.order.step(&self.list, false);
                self.open(0, false)?;
            }
        } else if auto && overlap {
            let actual = main.end.unwrap().saturating_sub(main.position);
            self.fade(actual);
            self.order.step(&self.list, false);
            self.open(actual, false)?;
        }
        Ok(self.main.is_some() || self.tail.is_some())
    }
}

#[derive(Default)]
pub(crate) struct Mixer {
    pub(super) decks: [Option<Deck>; 2],
}
impl Mixer {
    // Both the desk and a granted API request take a snapshot, preserve
    // the outgoing route and replace only after opening the new voice.
    pub(super) fn start(
        &mut self,
        target: usize,
        id: String,
        list: Playlist,
        index: Option<usize>,
        now: u64,
        output: Option<Endpoint>,
    ) -> Result<()> {
        ensure!(!list.songs.is_empty(), "Add audio to this playlist first");
        let seed = uuid::Uuid::new_v4().as_u128() as u64;
        let first = index.unwrap_or_else(|| {
            if list.mode == "shuffle" {
                seed as usize % list.songs.len()
            } else {
                0
            }
        });
        let slot = self
            .decks
            .get_mut(target)
            .ok_or_else(|| anyhow::anyhow!("Invalid playlist deck"))?;
        let deck = Deck::play(id, list, first, now, seed, output, slot.as_mut())?;
        *slot = Some(deck);
        Ok(())
    }
    pub(crate) fn dynamic_deck(&self) -> Option<(Option<&Path>, String, u64, u64, u8)> {
        let deck = self.decks.iter().flatten().next()?;
        let n = deck.index();
        let path = deck.list.songs.get(n)?;
        let (pos, end) = deck.position();
        Some((
            Some(path.as_path()),
            deck.list.title(n),
            pos,
            end.unwrap_or(0),
            deck.volume(),
        ))
    }
    pub(crate) fn stop_all(&mut self) {
        self.decks = [None, None];
    }
    pub(crate) fn running(&self) -> bool {
        self.decks.iter().any(Option::is_some)
    }
    pub(crate) fn tick(&mut self, now: u64, locked: bool) -> Option<String> {
        let mut note = None;
        for slot in &mut self.decks {
            if let Some(deck) = slot {
                match deck.tick(now, locked) {
                    Ok(true) => {
                        if !deck.notice.is_empty() {
                            note = Some(std::mem::take(&mut deck.notice));
                        }
                    }
                    Ok(false) => *slot = None,
                    Err(e) => {
                        note = Some(e.to_string());
                        *slot = None;
                    }
                }
            }
        }
        note
    }
}

#[cfg(test)]
#[path = "transport_tests.rs"]
mod tests;

use super::protocol::{Packet, Rate};
use std::time::{Duration, Instant};

pub(super) const TIMEOUT: Duration = Duration::from_millis(350);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    Follow,
    Clock,
    Send,
    Listen,
    Transmit,
}
impl Mode {
    pub fn output(self) -> bool {
        matches!(self, Self::Send | Self::Transmit)
    }
    pub fn audio(self) -> bool {
        matches!(self, Self::Listen | Self::Transmit)
    }
    pub fn title(self) -> &'static str {
        match self {
            Self::Follow => "Receive MTC",
            Self::Clock => "MIDI clock",
            Self::Send => "Send MTC",
            Self::Listen => "Receive LTC",
            Self::Transmit => "Send LTC",
        }
    }
    pub fn accepts(self, p: Packet) -> bool {
        use Packet::*;
        match self {
            Self::Follow => matches!(p, Locate(_) | Forward(_) | Reverse(_) | Stop),
            Self::Clock => matches!(p, Pointer(_) | Start | Continue | Stop | Tick),
            Self::Listen => matches!(p, Forward(_)),
            Self::Send | Self::Transmit => false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum State {
    Waiting,
    Located,
    Running,
    Stopped,
    Lost,
    Reverse,
    Preroll,
}
impl State {
    pub fn label(self) -> &'static str {
        match self {
            Self::Waiting => "Waiting for signal",
            Self::Located => "Located",
            Self::Running => "Synchronized",
            Self::Stopped => "Paused by source",
            Self::Lost => "Signal lost • paused",
            Self::Reverse => "Reverse • locating only",
            Self::Preroll => "Preroll",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Change {
    pub pos: u64,
    pub seek: Option<u64>,
    pub play: bool,
}

pub(super) struct Follower {
    mode: Mode,
    bpm: u32,
    offset: i64,
    pub rate: Rate,
    pub state: State,
    raw_us: u64,
    last: Option<Instant>,
    position: Option<u64>,
    locate: Option<u64>,
    pointer: Option<u64>,
}
impl Follower {
    pub fn new(mode: Mode, offset: i64, bpm: u32) -> Self {
        Self {
            mode,
            bpm,
            offset,
            rate: Rate::Pal,
            state: State::Waiting,
            raw_us: 0,
            last: None,
            position: None,
            locate: None,
            pointer: None,
        }
    }
    pub fn incoming(&self) -> u64 {
        self.raw_us / 1000
    }
    pub fn update(&mut self, msg: Packet, when: Instant) -> Option<Change> {
        use Packet::*;
        if !self.mode.accepts(msg) {
            return None;
        }
        let mut base = None;
        let prior = self.last;
        let mut action = match msg {
            Forward(label) => {
                // A complete MTC cycle spans two frames. Honor the first
                // frame's events as well when locking onto a new cycle.
                let n = label.number()?;
                self.rate = label.rate;
                self.raw_us = self.rate.millis(n + 2) * 1000;
                base = Some(self.rate.millis(n));
                State::Running
            }
            Locate(label) | Reverse(label) => {
                self.rate = label.rate;
                self.raw_us = self.rate.millis(label.number()?) * 1000;
                if matches!(msg, Reverse(_)) {
                    State::Reverse
                } else {
                    State::Located
                }
            }
            Pointer(n) => {
                self.raw_us = u64::from(n) * 15_000_000 / u64::from(self.bpm);
                self.pointer = Some(self.raw_us);
                State::Located
            }
            Start | Continue => {
                if msg == Start {
                    self.raw_us = self.pointer.take().unwrap_or(0);
                    self.position = None;
                }
                self.pointer = None;
                State::Running
            }
            Stop => State::Stopped,
            Tick => {
                // Many devices emit timing clocks at rest. Require an
                // explicit Start/Continue before permitting any cues.
                let elapsed = when.saturating_duration_since(prior?);
                if elapsed > TIMEOUT {
                    return self.expire(when);
                }
                self.raw_us += elapsed.as_micros() as u64;
                State::Running
            }
        };
        self.last = (action == State::Running).then_some(when);
        let corrected = self.incoming() as i64 + self.offset;
        let mut pos = corrected.max(0) as u64;
        if corrected < 0 && action == State::Running {
            action = State::Preroll;
        }
        let running = action == State::Running;
        let mut seek = None;
        if running {
            let anchored = self.position;
            if anchored.is_none_or(|old| pos < old || pos - old > 250) || self.locate.is_some() {
                let start = self
                    .locate
                    .or_else(|| base.map(|ms| (ms as i64 + self.offset).max(0) as u64))
                    .unwrap_or(pos);
                seek = Some(if start <= pos && pos - start <= 120 {
                    start
                } else {
                    pos
                });
            } else if let Some(old) = anchored {
                pos = old.max(pos);
            }
            self.locate = None;
            self.position = Some(pos);
        } else if matches!(action, State::Located | State::Reverse | State::Preroll) {
            self.locate = Some(pos);
        }
        self.state = action;
        Some(Change {
            pos,
            seek,
            play: running,
        })
    }
    pub fn expire(&mut self, now: Instant) -> Option<Change> {
        if now.saturating_duration_since(self.last?) <= TIMEOUT {
            return None;
        }
        self.last = None;
        self.state = State::Lost;
        Some(Change {
            pos: (self.incoming() as i64 + self.offset).max(0) as u64,
            seek: None,
            play: false,
        })
    }
}

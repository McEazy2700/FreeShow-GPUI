//! Project timeline timecode. Only the local operator can opt in. No open
//! port, callback or polling task exists by default.
mod audio;
mod follower;
mod ltc;
mod panel;
mod ports;
mod protocol;
#[cfg(test)]
mod tests;

use super::*;
use anyhow::Context as _;
use follower::{Change, Follower, Mode, State};
use freeshow_controls::Device;
use ports::{Sender, Source};
use protocol::Rate;
use std::sync::atomic::Ordering;

#[derive(Debug, Clone, Copy)]
enum Action {
    Toggle,
    Mode(Mode),
    Rate(Rate),
    Scan,
    Port(usize),
    Arm,
    Disarm,
}
struct Receiver {
    source: Source,
    clock: Follower,
}
enum Link {
    Receive(Receiver),
    Send(Sender, i64),
    Ltc(audio::Writer, i64),
}

pub(super) struct Bridge {
    open: bool,
    mode: Mode,
    rate: Rate,
    offset: Field,
    bpm: Field,
    ports: Vec<Device>,
    selected: Option<usize>,
    link: Option<Link>,
}
fn parse_offset(s: &str) -> Result<i64> {
    let n = s
        .trim()
        .parse::<i64>()
        .context("Enter a whole millisecond offset")?;
    ensure!(
        (-60_000..=60_000).contains(&n),
        "Use an offset from −60000 to 60000 ms"
    );
    Ok(n)
}
fn parse_bpm(s: &str) -> Result<u32> {
    let n = s.trim().parse::<u32>().context("Enter beats per minute")?;
    ensure!((20..=400).contains(&n), "Use 20–400 BPM");
    Ok(n)
}
impl Bridge {
    pub(super) fn new(w: &mut Window, cx: &mut Context<Desk>) -> Self {
        Self {
            open: false,
            mode: Mode::Follow,
            rate: Rate::Pal,
            offset: field("0", "ms", 1, w, cx),
            bpm: field("120", "BPM", 1, w, cx),
            ports: vec![],
            selected: None,
            link: None,
        }
    }
    pub(super) fn armed(&self) -> bool {
        self.link.is_some()
    }
    pub(super) fn receiving(&self) -> bool {
        matches!(self.link, Some(Link::Receive(_)))
    }
    pub(super) fn close(&mut self) {
        self.link = None;
    }
    pub(super) fn send(&mut self, pos: Option<u64>) -> Result<()> {
        let shifted = |offset: i64| pos.and_then(|p| u64::try_from(p as i64 + offset).ok());
        match &mut self.link {
            Some(Link::Send(tx, offset)) => tx.set(shifted(*offset))?,
            Some(Link::Ltc(tx, offset)) => tx.set(shifted(*offset))?,
            _ => {}
        }
        Ok(())
    }
}

impl Desk {
    pub(crate) fn close_hidden_timecode(&mut self, cx: &mut Context<Self>) {
        if self.timeline.timecode.armed()
            && (self.locked || self.page != "Timeline" || self.timeline.scope != Scope::Project)
        {
            self.cancel_timeline(cx);
        }
    }

    fn timecode_action(
        &mut self,
        cmd: Action,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let t = &mut self.timeline;
        ensure!(
            self.page == "Timeline" && t.scope == Scope::Project,
            "Choose the project timeline"
        );
        if matches!(cmd, Action::Disarm) {
            return self.timeline_button(Button::Stop, w, cx);
        }
        let b = &mut t.timecode;
        ensure!(
            !b.armed() && t.origin.is_none() && t.plan.is_none(),
            "Stop the timeline first"
        );
        match cmd {
            Action::Toggle => b.open = !b.open,
            Action::Mode(mode) => {
                if mode.audio() != b.mode.audio() || mode.output() != b.mode.output() {
                    b.ports.clear();
                    b.selected = None;
                }
                b.mode = mode;
            }
            Action::Rate(r) => b.rate = r,
            Action::Port(n) => {
                ensure!(n < b.ports.len(), "Scan devices first");
                b.selected = Some(n);
            }
            Action::Scan => {
                b.ports.clear();
                b.selected = None;
                b.ports = if b.mode.audio() {
                    audio::discover(b.mode.output())?
                } else {
                    let (inputs, outputs) = freeshow_controls::discover()?;
                    if b.mode.output() { outputs } else { inputs }
                };
                ensure!(!b.ports.is_empty(), "No compatible devices found");
            }
            Action::Arm => {
                ensure!(!self.locked, "Output is locked");
                let offset = parse_offset(&value(&b.offset, cx))?;
                let bpm = if b.mode == Mode::Clock {
                    parse_bpm(&value(&b.bpm, cx))?
                } else {
                    120
                };
                let port = b
                    .selected
                    .and_then(|n| b.ports.get(n))
                    .context("Scan and choose a port first")?;
                if b.mode == Mode::Transmit {
                    b.link = Some(Link::Ltc(audio::Writer::open(port, b.rate)?, offset));
                } else if b.mode == Mode::Send {
                    b.link = Some(Link::Send(Sender::open(port, b.rate)?, offset));
                } else {
                    let plan = Plan::build(
                        &self.selection.project,
                        self.selection.show,
                        self.selection.cue,
                        Scope::Project,
                    )?;
                    let source = Source::open(port, b.mode, b.rate)?;
                    self.follow_timecode(plan, source, offset, bpm, w, cx);
                }
            }
            Action::Disarm => unreachable!(),
        }
        Ok(())
    }
    fn follow_timecode(
        &mut self,
        plan: Plan,
        source: Source,
        offset: i64,
        bpm: u32,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let t = &mut self.timeline;
        t.timecode.link = Some(Link::Receive(Receiver {
            source,
            clock: Follower::new(t.timecode.mode, offset, bpm),
        }));
        t.plan = Some(plan);
        self.screen.advance = None;
        self.advance_on_end = false;
        self.start_timeline_task(w, cx);
    }
    pub(super) fn receive_timecode(
        &mut self,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let Some(Link::Receive(receiver)) = &mut self.timeline.timecode.link else {
            return Ok(());
        };
        ensure!(
            !receiver.source.overflow.load(Ordering::Acquire),
            "Timecode input disconnected or overloaded. Check the port and arm again."
        );
        let before = receiver.clock.state;
        let mut change = None;
        for (at, msg) in receiver.source.messages.try_iter().take(64) {
            if let Some(mut next) = receiver.clock.update(msg, at) {
                // Keep the initial seek point across a burst of contiguous
                // packets, but a later locate or stop supersedes that seek.
                if next.play
                    && next.seek.is_none()
                    && let Some(Change {
                        seek: Some(pos), ..
                    }) = change
                {
                    next.seek = Some(pos);
                }
                change = Some(next);
            }
        }
        let Some(Change { pos, seek, play }) = receiver.clock.expire(Instant::now()).or(change)
        else {
            return Ok(());
        };
        let state = receiver.clock.state;
        let running = self.timeline.origin.is_some();
        let pos = pos.min(sequence::MAX);
        if !play {
            if running {
                self.timeline_media(true)?;
            }
            self.timeline.origin = None;
            if self.timeline.pos != pos || before != state {
                self.timeline.pos = pos;
                self.timeline.set_time(pos, w, cx);
                cx.notify();
            }
            return Ok(());
        }
        if let Some(start) = seek {
            // A discontinuity restores active media and slide state but
            // never replays past automation or re-fires skipped commands.
            let mut plan = self
                .timeline
                .plan
                .take()
                .context("Project timeline unavailable")?;
            self.stop_timeline_media(cx);
            let active = plan.seek(start.min(pos));
            for i in active {
                self.fire(&plan.events[i], pos, w, cx)?;
            }
            self.timeline.plan = Some(plan);
            self.sync(cx);
        } else if !running {
            self.timeline_media(false)?;
        }
        self.timeline.pos = pos;
        self.timeline.origin = Some((Instant::now(), pos));
        Ok(())
    }
}

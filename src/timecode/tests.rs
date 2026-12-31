use super::{
    Action, Button, Change, Follower, Mode, Operation, Plan, Rate, Scope, Source, State, parse_bpm,
    parse_offset, protocol, sequence,
};
use crate::{Cmd, Desk};
use gpui::{Context, Window};
use protocol::{
    Decoder,
    Packet::{self, *},
};
use std::time::{Duration, Instant};

#[test]
fn smpte_rates_wrap_and_drop_invalid_labels() {
    for (rate, frames) in Rate::ALL
        .into_iter()
        .zip([2073600, 2160000, 2589408, 2592000])
    {
        assert_eq!(rate.label(frames), rate.label(0));
        assert_eq!(rate.label(frames - 1).number(), Some(frames - 1));
        assert_eq!(rate.millis(frames), 0);
        for frame in (0..frames).step_by(997) {
            assert_eq!(rate.label(frame).number(), Some(frame));
            assert_eq!(rate.frame(rate.millis(frame) + 1), frame);
        }
    }
    let r = Rate::Drop;
    for n in 0..1440 {
        let first = n * 1800 - 2 * (n - n / 10) + if n % 10 == 0 { 0 } else { 2 };
        let label = r.label(first);
        assert_eq!(
            (label.h, label.m, label.s, label.f),
            (
                (n / 60) as u8,
                (n % 60) as u8,
                0,
                if n % 10 == 0 { 0 } else { 2 }
            )
        );
        for frame in first.saturating_sub(4)..=first + 4 {
            assert_eq!(r.label(frame).number(), Some(frame));
        }
    }
    assert_eq!(r.label(1799).to_string(), "00:00:59;29");
    assert_eq!(r.label(1800).to_string(), "00:01:00;02");
    assert_eq!(r.label(17982).to_string(), "00:10:00;00");
    assert_eq!(r.millis(17982), 599999);
    assert_eq!(Rate::Pal.quarter(1), Duration::from_millis(10));
    assert_eq!(Rate::Drop.quarter(120000), Duration::from_secs(1001));
}

#[test]
fn full_quarter_and_reverse_frames_round_trip_at_each_rate() {
    for r in Rate::ALL {
        let mut decoder = Decoder::default();
        for n in [0, 1, 12, 23, 1799, 1800, 17982, 1563536] {
            let stamp = r.label(n);
            assert_eq!(decoder.decode(&stamp.full()), Some(Locate(stamp)));
            for i in 0..8 {
                assert_eq!(
                    decoder.decode(&stamp.piece(i)),
                    (i == 7).then_some(Forward(stamp))
                );
            }
            for i in (0..8).rev() {
                assert_eq!(
                    decoder.decode(&stamp.piece(i)),
                    (i == 0).then_some(Reverse(stamp))
                );
            }
        }
    }
}

#[test]
fn corrupt_sequences_and_unrelated_messages_cannot_start_playback() {
    let mut d = Decoder::default();
    for msg in [
        &[][..],
        &[0xf0],
        &[0xf1, 0xff],
        &[0xfa, 0],
        &[0x90, 60, 100],
        &[0xf0, 127, 127, 1, 1, 24, 0, 0, 0, 247],
        &[0xf0, 127, 127, 1, 1, 0, 60, 0, 0, 247],
        &[0xf0, 127, 127, 1, 1, 0, 0, 60, 0, 247],
        &[0xf0, 127, 127, 1, 1, 0, 0, 0, 24, 247],
        &[0xf0, 127, 127, 1, 1, 64, 1, 0, 1, 247],
        &[0xf0, 127, 127, 1, 1, 128, 0, 0, 0, 247],
        &[0xf0, 127, 127, 1, 1, 0, 0, 0, 0, 246],
        &[0xf2, 128, 0],
    ] {
        assert_eq!(d.decode(msg), None);
    }
    let a = Rate::Pal.label(1499);
    let b = Rate::Pal.label(1501);
    for i in [0, 1, 2, 4, 5, 6, 7] {
        assert_eq!(d.decode(&a.piece(i)), None);
    }
    let packets: Vec<_> = (0..8).filter_map(|i| d.decode(&b.piece(i))).collect();
    assert_eq!(packets, [Forward(b)]);
}

#[test]
fn follower_handles_preroll_locate_loss_rewind_and_resume() {
    let mut f = Follower::new(Mode::Follow, -160, 120);
    let now = Instant::now();
    let label = |n| Rate::Pal.label(n);
    assert!(f.update(Start, now).is_none());
    assert!(!f.update(Locate(label(0)), now).unwrap().play);
    assert!(!f.update(Forward(label(0)), now).unwrap().play);
    assert_eq!(f.state, State::Preroll);
    assert_eq!(
        f.update(Forward(label(2)), now),
        Some(Change {
            pos: 0,
            seek: Some(0),
            play: true
        })
    );
    assert_eq!(
        f.update(Forward(label(4)), now),
        Some(Change {
            pos: 80,
            seek: None,
            play: true
        })
    );
    assert!(f.expire(now + Duration::from_millis(250)).is_none());
    let later = now + Duration::from_secs(1);
    assert_eq!(
        f.expire(later),
        Some(Change {
            pos: 80,
            seek: None,
            play: false
        })
    );
    assert_eq!(f.state, State::Lost);
    assert!(f.expire(later).is_none());
    assert_eq!(
        f.update(Forward(label(500)), later).unwrap().seek,
        Some(19840)
    );
    assert_eq!(f.update(Forward(label(8)), later).unwrap().seek, Some(160));
    assert!(!f.update(Reverse(label(6)), later).unwrap().play);
    assert!(!f.update(Stop, later).unwrap().play);
}

#[test]
fn song_position_clock_transport_ignores_idle_ticks() {
    let mut d = Decoder::default();
    let mut f = Follower::new(Mode::Clock, 10, 120);
    let at = Instant::now();
    assert_eq!(d.decode(&[0xf2, 4, 1]), Some(Pointer(132)));
    assert_eq!(d.decode(&[0xfa]), Some(Start));
    assert_eq!(d.decode(&[0xfb]), Some(Continue));
    assert_eq!(d.decode(&[0xfc]), Some(Stop));
    assert_eq!(d.decode(&[0xf8]), Some(Tick));
    assert!(f.update(Tick, at).is_none());
    assert!(f.update(Forward(Rate::Pal.label(10)), at).is_none());
    assert_eq!(f.update(Pointer(132), at).unwrap().pos, 16510);
    assert_eq!(f.update(Start, at).unwrap().pos, 16510);
    let later = at + Duration::from_millis(20);
    assert_eq!(f.update(Tick, later).unwrap().pos, 16530);
    assert!(!f.update(Stop, later).unwrap().play);
    assert!(f.update(Tick, later).is_none());
    assert_eq!(f.update(Continue, later).unwrap().pos, 16530);
    assert!(!f.update(Tick, later + Duration::from_secs(4)).unwrap().play);
    assert!(f.update(Tick, later + Duration::from_secs(5)).is_none());
    assert_eq!(
        f.update(Start, later + Duration::from_secs(5)).unwrap().pos,
        10
    );
}

#[test]
fn timecode_parameters_are_bounded() {
    for s in ["", "1.5", "60001", "-60001", "NaN"] {
        assert!(parse_offset(s).is_err());
    }
    assert_eq!(parse_offset("-60000").unwrap(), -60000);
    assert_eq!(parse_offset("+60000").unwrap(), 60000);
    for s in ["0", "-1", "19", "401", ""] {
        assert!(parse_bpm(s).is_err());
    }
    assert_eq!(parse_bpm("120").unwrap(), 120);
}

impl Desk {
    pub(in crate::timeline) fn timecode_check(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        // Exercise the production poll/dispatch path using a virtual input.
        // No MIDI device or OS permissions are needed on a CI host.
        assert!(!self.timeline.timecode.armed());
        self.timeline_button(Button::Scope(Scope::Project), w, cx)
            .unwrap();
        self.timecode_action(Action::Toggle, w, cx).unwrap();
        assert!(self.timecode_action(Action::Arm, w, cx).is_err());
        let (source, tx) = Source::fixture();
        let mut plan = Plan::default();
        for (time, n) in [(0, 0), (120, 1)] {
            plan.events.push(sequence::Event {
                time,
                op: Operation::Slide(self.selection.show, n, 0),
                duration: 0,
            });
        }
        plan.end = 120;
        self.follow_timecode(plan, source, 0, 120, w, cx);
        let mut poll = |desk: &mut Desk, p: Packet| {
            tx.send((Instant::now(), p)).unwrap();
            desk.timeline_tick(w, cx).unwrap();
        };
        poll(self, Locate(Rate::Pal.label(0)));
        assert!(self.timeline.origin.is_none());
        poll(self, Forward(Rate::Pal.label(0)));
        assert_eq!(self.timeline.pos, 80);
        assert_eq!(self.selection.cue, 0);
        poll(self, Forward(Rate::Pal.label(2)));
        assert_eq!(self.selection.cue, 1);
        poll(self, Stop);
        assert!(self.timeline.origin.is_none());
        poll(self, Reverse(Rate::Pal.label(0)));
        assert_eq!(self.selection.cue, 1);
        poll(self, Forward(Rate::Pal.label(0)));
        assert_eq!(self.selection.cue, 0);
        self.timecode_action(Action::Disarm, w, cx).unwrap();
        assert!(tx.send((Instant::now(), Start)).is_err());
        assert!(!self.timeline.timecode.receiving());
        // Page changes must release the audio stream before hiding its
        // indicator, including direct assignments from import workflows.
        for normal in [true, false] {
            let (source, tx) = Source::fixture();
            self.timecode_action(Action::Mode(Mode::Listen), w, cx)
                .unwrap();
            self.follow_timecode(Plan::default(), source, 0, 120, w, cx);
            if normal {
                self.handle(Cmd::Page("Show"), w, cx);
            } else {
                self.page = "Show";
                self.sync(cx);
            }
            assert!(!self.timeline.timecode.armed());
            assert!(
                tx.send((Instant::now(), Forward(Rate::Pal.label(0))))
                    .is_err()
            );
            self.handle(Cmd::Page("Timeline"), w, cx);
        }
        self.timecode_action(Action::Mode(Mode::Follow), w, cx)
            .unwrap();
        self.timecode_action(Action::Toggle, w, cx).unwrap();
        self.timeline_button(Button::Scope(Scope::Show), w, cx)
            .unwrap();
    }
}

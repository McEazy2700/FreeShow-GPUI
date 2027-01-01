use super::*;
use std::cell::Cell;

struct Fake {
    path: std::path::PathBuf,
    state: Cell<Status>,
    output: Option<Endpoint>,
    broken: Cell<bool>,
}
impl Fake {
    fn at(&self, pos: u64) {
        self.state.set(Status {
            position_ms: pos,
            ..self.state.get()
        });
    }
}
impl Stream for Fake {
    fn start(path: &Path, volume: u8, output: Option<Endpoint>) -> Result<Self> {
        ensure!(path != Path::new("missing.wav"), "Missing test file");
        Ok(Self {
            path: path.to_owned(),
            state: Cell::new(Status {
                volume,
                duration_ms: 10_000,
                ..Default::default()
            }),
            output,
            broken: Cell::new(false),
        })
    }
    fn sample(&self) -> Result<Status> {
        ensure!(!self.broken.get(), "Decoder failure");
        Ok(self.state.get())
    }
    fn command(&self, c: Control) -> Result<()> {
        let mut s = self.state.get();
        match c {
            Control::Pause(v) => s.paused = v,
            Control::Mute(v) => s.muted = v,
            Control::Volume(v) => s.volume = v,
            Control::Seek(v) => s.position_ms = v,
            Control::Repeat(v) => s.repeat = v,
        }
        self.state.set(s);
        Ok(())
    }
}
fn list() -> Playlist {
    let mut p = Playlist {
        looping: false,
        ..Playlist::default()
    };
    for s in ["first.wav", "second.wav", "third.wav"] {
        p.insert(s.into());
    }
    p
}
fn play(p: Playlist) -> Deck<Fake> {
    Deck::play("example".into(), p, 0, 0, 42, None, None).unwrap()
}
fn active(d: &Deck<Fake>) -> &Fake {
    &d.main.as_ref().unwrap().stream
}
fn tail(d: &Deck<Fake>) -> &Fake {
    &d.tail.as_ref().unwrap().voice.stream
}
#[test]
fn cues_wait_muted_for_seek_and_apply_fades() {
    let mut p = list();
    p.volume = 0.8;
    p.auto_next = false;
    p.gpui_cues[0] = Cue {
        start_ms: 2000,
        end_ms: Some(8000),
        fade_in_ms: 1000,
        fade_out_ms: 2000,
        level: 50,
        ..Cue::default()
    };
    let mut deck = play(p);
    assert_eq!(active(&deck).state.get().volume, 0);
    deck.tick(0, false).unwrap();
    assert_eq!(active(&deck).state.get().position_ms, 2000);
    for (pos, level) in [(2000, 0), (2500, 20), (3000, 40), (6000, 40), (7000, 20)] {
        active(&deck).at(pos);
        deck.tick(pos, false).unwrap();
        assert_eq!(active(&deck).state.get().volume, level);
    }
    active(&deck).at(8000);
    assert!(!deck.tick(8000, false).unwrap());
}
#[test]
fn crossfade_and_pause_preserve_gain_and_bound_voices() {
    let mut p = list();
    p.crossfade = 2.;
    let mut d = play(p);
    active(&d).at(8000);
    d.tick(8000, false).unwrap();
    assert_eq!(d.index(), 1);
    assert_eq!(active(&d).state.get().volume, 0);
    assert_eq!(tail(&d).state.get().volume, 100);
    active(&d).at(1000);
    d.tick(9000, false).unwrap();
    assert_eq!(active(&d).state.get().volume, 50);
    assert_eq!(tail(&d).state.get().volume, 50);
    d.control(Control::Pause(true)).unwrap();
    d.tick(17_000, false).unwrap();
    assert!(active(&d).state.get().paused && tail(&d).state.get().paused);
    assert_eq!(tail(&d).state.get().volume, 50);
    d.control(Control::Pause(false)).unwrap();
    d.control(Control::Mute(true)).unwrap();
    assert!(active(&d).state.get().muted && tail(&d).state.get().muted);
    active(&d).at(2000);
    d.tick(18000, false).unwrap();
    assert!(d.tail.is_none());
    assert_eq!(active(&d).state.get().volume, 100);
}
#[test]
fn independent_sequences_end_once_and_obey_output_lock() {
    let mut a = play(list());
    let mut b = play(list());
    active(&a).at(10_000);
    assert!(a.tick(10000, false).unwrap());
    assert_eq!(a.index(), 1);
    assert_eq!(b.index(), 0);
    active(&b).at(10_000);
    assert!(!b.tick(10000, true).unwrap());
    assert!(a.tick(10100, false).unwrap());
    active(&a).at(10_000);
    assert!(a.tick(20000, false).unwrap());
    assert_eq!(a.index(), 2);
    active(&a).at(10_000);
    assert!(!a.tick(30000, false).unwrap());
}
#[test]
fn shuffle_bags_are_permutations_and_do_not_repeat_at_boundaries() {
    let mut p = list();
    p.looping = true;
    p.mode = "shuffle".into();
    let mut d = play(p);
    let mut last = None;
    for _ in 0..25 {
        let mut pass = vec![];
        for _ in 0..3 {
            assert_ne!(last, Some(d.index()));
            last = Some(d.index());
            pass.push(d.index());
            d.step(false).unwrap();
        }
        pass.sort_unstable();
        assert_eq!(pass, [0, 1, 2]);
    }
}
#[test]
fn broken_files_do_not_spin_and_bad_decoder_errors_surface() {
    let mut p = list();
    p.songs[0] = "missing.wav".into();
    let d = play(p.clone());
    assert_eq!(d.index(), 1);
    assert!(!d.notice.is_empty());
    p.looping = true;
    p.songs.fill("missing.wav".into());
    assert!(Deck::<Fake>::play("broken".into(), p, 0, 0, 77, None, None).is_err());
    let mut d = play(list());
    active(&d).broken.set(true);
    assert!(d.tick(20, false).unwrap());
    assert_eq!(d.index(), 1);
    assert!(d.notice.contains("Decoder failure"));
    active(&d).broken.set(true);
    assert!(d.tick(40, false).unwrap());
    active(&d).broken.set(true);
    assert!(d.tick(60, false).is_err());
}
#[test]
fn manual_fade_and_seeking() {
    let mut d = play(list());
    d.tick(0, false).unwrap();
    d.control(Control::Seek(5400)).unwrap();
    d.tick(10, false).unwrap();
    d.tick(20, false).unwrap();
    assert_eq!(d.position().0, 5400);
    d.control(Control::Volume(70)).unwrap();
    d.tick(30, false).unwrap();
    d.fade(2000);
    assert!(d.tick(1030, false).unwrap());
    assert_eq!(tail(&d).state.get().volume, 35);
    assert!(!d.tick(2030, false).unwrap());
}

#[test]
fn manual_replacement_preserves_the_old_voice_and_mute() {
    let mut old = play(list());
    old.control(Control::Mute(true)).unwrap();
    let mut p = list();
    p.crossfade = 2.;
    let mut next = Deck::play("second".into(), p, 2, 20, 41, None, Some(&mut old)).unwrap();
    assert!(active(&next).state.get().muted);
    assert_eq!(active(&next).state.get().volume, 0);
    assert_eq!(tail(&next).state.get().volume, 100);
    active(&next).at(1000);
    next.tick(1020, false).unwrap();
    assert_eq!(tail(&next).state.get().volume, 50);
    assert_eq!(active(&next).state.get().volume, 50);
}

#[test]
fn route_stays_with_each_deck_and_crossfades_do_not_leak_to_an_old_device() {
    let a = Some(Endpoint::new("a".into(), "Main".into()).unwrap());
    let b = Some(Endpoint::new("b".into(), "Monitor".into()).unwrap());
    let mut first = Deck::<Fake>::play("A".into(), list(), 0, 0, 41, a.clone(), None).unwrap();
    let other = Deck::<Fake>::play("B".into(), list(), 0, 0, 42, b.clone(), None).unwrap();
    assert_eq!(active(&first).output, a);
    assert_eq!(active(&other).output, b);
    first.step(false).unwrap();
    assert_eq!(active(&first).output, a);
    let mut replacement = list();
    replacement.crossfade = 2.;
    let new = Deck::<Fake>::play(
        "A".into(),
        replacement,
        0,
        0,
        43,
        b.clone(),
        Some(&mut first),
    )
    .unwrap();
    assert_eq!(active(&new).output, b);
    assert!(new.tail.is_none());
}

#[test]
fn processed_cue_uses_a_deck_snapshot_and_bypass_selects_the_original() {
    let mut p = list();
    let leaf = "fx-abcdefghijklmnopqrstuvwx.wav";
    p.gpui_cues[0].effects = Some(
        serde_json::from_value(serde_json::json!({
            "file":leaf,"settings":{"gain":-6},"bypass":false
        }))
        .unwrap(),
    );
    let first = play(p.clone());
    p.gpui_cues[0].effects.as_mut().unwrap().bypass = true;
    let second = play(p);
    assert_eq!(
        active(&first).path,
        crate::home().join("audio-renders").join(leaf)
    );
    assert_eq!(active(&second).path, Path::new("first.wav"));
}

use super::*;
use crate::camera::{Camera, LOST, Mailbox, Sample};
use std::{sync::mpsc, thread};

fn source() -> Identity {
    Identity {
        hwnd: 31,
        process: 47,
        thread: 11,
        class: "SpreadsheetFrame".into(),
        title: "Results – Q4".into(),
        client: [1231, 803],
    }
}
fn pixels(c: u8) -> Frame {
    Frame {
        width: 2,
        height: 1,
        bgra: vec![c; 8],
    }
}

#[test]
fn same_title_does_not_authorize_another_window_thread_or_process() {
    let now = Instant::now();
    let target = Target {
        identity: source(),
        seen: now,
    };
    assert!(target.review(now, &source()).is_ok());
    assert!(
        target
            .review(now + Duration::from_secs(90), &source())
            .is_err()
    );
    // Activation expires, but an already authorized, unchanged window stays valid.
    assert!(target.check(&source()).is_ok());
    for changed in [
        Identity {
            hwnd: 55,
            ..source()
        },
        Identity {
            process: 56,
            ..source()
        },
        Identity {
            thread: 122,
            ..source()
        },
        Identity {
            class: "HostWindow".into(),
            ..source()
        },
        Identity {
            title: "Private notes".into(),
            ..source()
        },
        Identity {
            client: [1231, 801],
            ..source()
        },
    ] {
        assert!(target.review(now, &changed).is_err());
        assert!(target.check(&changed).is_err());
    }
}

#[test]
fn reject_own_windows_shell_windows_invisible_titles_and_invalid_dimensions() {
    assert!(source().validate(999).is_ok());
    assert!(source().validate(source().process).is_err());
    for bad in [
        Identity {
            hwnd: 0,
            ..source()
        },
        Identity {
            process: 0,
            ..source()
        },
        Identity {
            thread: 0,
            ..source()
        },
        Identity {
            class: "WorkerW".into(),
            ..source()
        },
        Identity {
            class: "#32770".into(),
            ..source()
        },
        Identity {
            title: "   ".into(),
            ..source()
        },
        Identity {
            title: "title\nnext row".into(),
            ..source()
        },
        Identity {
            title: "misleading\u{202e}title".into(),
            ..source()
        },
        Identity {
            title: "x".repeat(1025),
            ..source()
        },
        Identity {
            client: [10, 0],
            ..source()
        },
    ] {
        assert!(bad.validate(999).is_err());
    }
}

impl Format {
    fn bytes(&self) -> usize {
        self.source[0] * self.source[1] * 4
    }
    fn frame(&self, src: &[u8]) -> Result<Frame> {
        let mut bgra = Vec::new();
        for (y, row) in src.chunks(self.source[0] * 4).enumerate() {
            self.append(&mut bgra, y, row)?;
        }
        self.finish(bgra)
    }
}

#[test]
fn exact_window_copy_preserves_odd_width_and_clears_hidden_colors() {
    let f = Format::new([3, 2]).unwrap();
    let src = vec![
        1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 33, 44, 55, 0, 11, 12, 13, 17, 88, 77, 66, 255,
    ];
    assert_eq!(src.len(), f.bytes());
    assert!(f.frame(&src[..23]).is_err());
    let frame = f.frame(&src).unwrap();
    assert_eq!([frame.width, frame.height], [3, 2]);
    assert_eq!(
        frame.bgra,
        [
            1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 0, 0, 0, 255, 11, 12, 13, 255, 88, 77, 66,
            255
        ]
    );
    assert!(f.append(&mut Vec::new(), 1, &src[..12]).is_err());
    assert!(f.finish(vec![0; 14]).is_err());
}

#[test]
fn portrait_landscape_and_extreme_window_bounds_scale_without_stretching() {
    for (size, out) in [
        ([4096, 2160], [1920, 1013]),
        ([3840, 2160], [1920, 1080]),
        ([1080, 1920], [608, 1080]),
        ([2, 2160], [1, 1080]),
        ([833, 414], [833, 414]),
    ] {
        let f = Format::new(size).unwrap();
        assert_eq!(f.size, out);
        assert!(f.bytes() <= 4096 * 2160 * 4);
    }
    for bad in [
        [0, 14],
        [2, 0],
        [4097, 10],
        [32, 2161],
        [u32::MAX, u32::MAX],
    ] {
        assert!(Format::new(bad).is_err());
    }
    let f = Format::new([3840, 4]).unwrap();
    let mut input = vec![0; f.bytes()];
    for (idx, c) in [(0, 1), (1, 2), (2, 3), (3840 * 2, 4), (3840 * 3 - 2, 5)] {
        input[idx * 4..idx * 4 + 4].copy_from_slice(&[c, 0, 0, 255]);
    }
    let frame = f.frame(&input).unwrap();
    assert_eq!((frame.width, frame.height), (1920, 2));
    assert_eq!(
        (
            frame.bgra[0],
            frame.bgra[4],
            frame.bgra[1920 * 4],
            frame.bgra[1920 * 8 - 4]
        ),
        (1, 3, 4, 5)
    );
}

#[test]
fn stalled_window_worker_prevents_reading_or_taking_stale_pixels() {
    let mut box_ = Mailbox {
        latest: Some(pixels(33)),
        heartbeat: Some(Instant::now() - LOST - Duration::from_millis(1)),
        ..Default::default()
    };
    assert!(box_.poll().is_err());
    assert!(box_.take().is_err());
}

#[test]
fn manual_take_rejects_in_flight_preview_then_survives_static_content_and_ends_on_loss() {
    // The synthetic worker pauses during readback, spanning the operator's
    // click. Only a new frame from the rearmed backend may appear afterward.
    let (events, rx) = mpsc::channel();
    let (next, commands) = mpsc::channel();
    let wait = Duration::from_secs(3);
    let capture = Camera::spawn(true, move || {
        Ok(move |take| {
            let _ = events.send(take);
            match commands.recv_timeout(wait)? {
                0 => Ok(Sample::Waiting),
                1 => Ok(Sample::Still),
                2 => anyhow::bail!("window closed"),
                n => Ok(Sample::Frame(pixels(n))),
            }
        })
    })
    .unwrap();
    assert!(!rx.recv_timeout(wait).unwrap());
    next.send(11).unwrap();
    assert!(!rx.recv_timeout(wait).unwrap());
    assert_eq!(capture.poll().unwrap().unwrap().bgra[0], 11);
    capture.discard_preview().unwrap();
    next.send(12).unwrap();
    assert!(rx.recv_timeout(wait).unwrap());
    assert!(capture.poll().unwrap().is_none());
    next.send(0).unwrap();
    assert!(!rx.recv_timeout(wait).unwrap());
    assert!(capture.poll().unwrap().is_none());
    next.send(13).unwrap();
    assert!(!rx.recv_timeout(wait).unwrap());
    assert_eq!(capture.poll().unwrap().unwrap().bgra[0], 13);
    next.send(1).unwrap();
    assert!(!rx.recv_timeout(wait).unwrap());
    assert!(capture.poll().unwrap().is_none());
    next.send(14).unwrap();
    assert!(!rx.recv_timeout(wait).unwrap());
    next.send(2).unwrap();
    let at = Instant::now();
    while !capture.worker.is_finished() {
        assert!(at.elapsed() < wait);
        thread::sleep(Duration::from_millis(1));
    }
    assert!(capture.poll().is_err());
    assert!(capture.mailbox.lock().unwrap().latest.is_none());
}

#[test]
fn even_a_matching_hwnd_must_remain_visible_unminimized_and_unprotected() {
    let allowed = Visibility {
        top_level: true,
        visible: true,
        minimized: false,
        cloaked: false,
        blocked: false,
    };
    assert!(allowed.check().is_ok());
    for hidden in [
        Visibility {
            top_level: false,
            ..allowed
        },
        Visibility {
            visible: false,
            ..allowed
        },
        Visibility {
            minimized: true,
            ..allowed
        },
        Visibility {
            cloaked: true,
            ..allowed
        },
        Visibility {
            blocked: true,
            ..allowed
        },
    ] {
        assert!(hidden.check().is_err());
    }
}

use super::{Crop, Request, Session, Status};
use std::sync::{Arc, Mutex, atomic::AtomicBool};
#[test]
fn input_validation_limits_source_names_and_groups() {
    for name in ["", "  ", "bad\0id", "back\\slash", "bad?", "quote\""] {
        assert!(Request::new(name, "", 30).is_err());
    }
    for group in ["one,,two", "a,b,c,d,e,f,g,h,i", "a\0b"] {
        assert!(Request::new("Show", group, 25).is_err());
    }
    let request = Request::new(" Test ", "Room A, Room B", 15).unwrap();
    assert_eq!(request.name(), "Test");
    assert_eq!(request.groups(), "Room A,Room B");
    assert_eq!(request.fps(), 15);
    assert!(Request::new("Test", "", 0).is_err());
}
#[test]
fn frame_crop_bounds_and_padding_use_only_client_pixels() {
    let crop = Crop::new([9, 6], [1, 2], [5, 2]).unwrap();
    assert_eq!(crop.width, 4);
    let mut out = vec![0u8; 32];
    let mut data = vec![255u8; 48];
    data[..16].fill(1);
    data[24..40].fill(2);
    crop.copy(&data, 24, &mut out).unwrap();
    assert_eq!(out[..16], [1; 16]);
    assert_eq!(out[16..], [2; 16]);
    assert!(crop.copy(&data, 0, &mut out).is_err());
    assert!(crop.copy(&data[..47], 24, &mut out).is_err());
    for (origin, size) in [
        ([-1, 0], [4, 2]),
        ([6, 0], [4, 2]),
        ([0, 4], [8, 4]),
        ([0, 0], [1, 1]),
        ([0, 0], [i32::MAX, 4]),
    ] {
        assert!(Crop::new([9, 6], origin, size).is_err());
    }
    assert!(Crop::new([7680, 4320], [0, 0], [7680, 4320]).is_err());
}
#[test]
fn stop_wakes_an_idle_worker_and_is_idempotent() {
    let flag = Arc::new(AtomicBool::new(false));
    let stop = flag.clone();
    let mut session = Session {
        status: Arc::new(Mutex::new(Status::default())),
        stopped: flag,
        worker: Some(std::thread::spawn(move || {
            while !stop.load(std::sync::atomic::Ordering::Acquire) {
                std::thread::park();
            }
            Ok(())
        })),
        #[cfg(windows)]
        binding: None,
    };
    assert!(session.finished().is_none());
    session.stop();
    session.stop();
    let start = std::time::Instant::now();
    loop {
        if let Some(result) = session.finished() {
            result.unwrap();
            break;
        }
        assert!(start.elapsed().as_secs() < 5);
        std::thread::yield_now();
    }
    assert!(session.stopping());
}

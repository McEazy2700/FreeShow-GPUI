use super::{pixels::Format, stream::Connection, *};
use std::{ffi::c_void, ptr::null_mut};

#[test]
fn only_recent_private_numeric_advertisements_are_eligible() {
    let now = Instant::now();
    for address in [
        "10.3.4.1:5960",
        "172.18.1.10:5960",
        "192.168.1.34:5962",
        "169.254.1.8:6118",
        "[fd00::8]:5961",
    ] {
        let s = Source::discovered("Media PC (Test)", address, now).unwrap();
        assert_eq!(s.address().to_string(), address);
        assert!(!s.expired());
    }
    for address in [
        "127.0.0.1:5960",
        "0.0.0.0:80",
        "8.8.8.8:53",
        "[::1]:5960",
        "[::ffff:127.0.0.1]:80",
        "[ff02::1]:5960",
        "10.0.0.1:0",
        "224.0.0.1:5960",
        "239.1.2.3:5961",
        "localhost:80",
        "https://10.0.0.4:5960",
        "10.0.0.4:5960/path",
    ] {
        assert!(
            Source::discovered("Test", address, now).is_err(),
            "{address}"
        );
    }
    for name in [
        " ",
        "bad\0name",
        "a\nb",
        "\u{202e}hidden",
        "\u{2068}spoof",
        &"x".repeat(254),
    ] {
        assert!(Source::discovered(name, "10.0.0.4:5960", now).is_err());
    }
    let old = Source::discovered("Test", "10.0.0.4:5960", now - Duration::from_secs(61)).unwrap();
    assert!(old.expired());
}

fn video(data: &mut [u8]) -> abi::Video {
    abi::Video {
        width: 2,
        height: 2,
        format: u32::from_le_bytes(*b"BGRX"),
        rate: 30000,
        divisor: 1001,
        aspect: 1.,
        scan: 1,
        pixels: data.as_mut_ptr(),
        stride: 12,
        ..Default::default()
    }
}

#[test]
fn padded_bgrx_and_bgra_preserve_color_and_skip_padding() {
    let mut data = [
        1, 2, 3, 0, 4, 5, 6, 1, 99, 99, 99, 99, 7, 8, 9, 2, 10, 11, 12, 3,
    ];
    let mut v = video(&mut data);
    let opaque = Format::check(&v).unwrap();
    let frame = unsafe { opaque.copy(v.pixels, vec![0u8; 36]) };
    assert_eq!(
        frame.bgra,
        [1, 2, 3, 255, 4, 5, 6, 255, 7, 8, 9, 255, 10, 11, 12, 255]
    );
    v.format = u32::from_le_bytes(*b"BGRA");
    let alpha = Format::check(&v).unwrap();
    assert!(!opaque.compatible(alpha));
    let frame = unsafe { alpha.copy(v.pixels, frame.bgra) };
    assert_eq!(
        frame.bgra,
        [1, 2, 3, 0, 4, 5, 6, 1, 7, 8, 9, 2, 10, 11, 12, 3]
    );
}

#[test]
fn oversize_input_is_scaled_before_entering_the_ui() {
    let mut data = vec![0; 3840 * 4 * 4];
    data[..4].copy_from_slice(&[10, 11, 12, 0]);
    data[8..12].copy_from_slice(&[20, 21, 22, 0]);
    data[3840 * 4 * 2..][..4].copy_from_slice(&[30, 31, 32, 0]);
    let mut v = video(&mut data);
    v.width = 3840;
    v.height = 4;
    v.stride = 3840 * 4;
    let frame = unsafe { Format::check(&v).unwrap().copy(v.pixels, Vec::new()) };
    assert_eq!((frame.width, frame.height), (1920, 2));
    assert_eq!(&frame.bgra[..8], [10, 11, 12, 255, 20, 21, 22, 255]);
    assert_eq!(&frame.bgra[1920 * 4..][..4], [30, 31, 32, 255]);
}

#[test]
fn malformed_video_headers_are_rejected_before_copy() {
    let mut data = [0; 24];
    for bad in [
        abi::Video {
            width: i32::MAX,
            ..video(&mut data)
        },
        abi::Video {
            height: 2161,
            ..video(&mut data)
        },
        abi::Video {
            width: -1,
            ..video(&mut data)
        },
        abi::Video {
            height: 0,
            ..video(&mut data)
        },
        abi::Video {
            stride: 7,
            ..video(&mut data)
        },
        abi::Video {
            stride: -8,
            ..video(&mut data)
        },
        abi::Video {
            stride: 65536,
            height: 2160,
            ..video(&mut data)
        },
        abi::Video {
            divisor: 0,
            ..video(&mut data)
        },
        abi::Video {
            rate: 1_000_001,
            ..video(&mut data)
        },
        abi::Video {
            rate: 250,
            divisor: 1,
            ..video(&mut data)
        },
        abi::Video {
            scan: 2,
            ..video(&mut data)
        },
        abi::Video {
            aspect: f32::NAN,
            ..video(&mut data)
        },
        abi::Video {
            format: u32::from_le_bytes(*b"UYVY"),
            ..video(&mut data)
        },
        abi::Video {
            pixels: null_mut(),
            ..video(&mut data)
        },
    ] {
        assert!(Format::check(&bad).is_err());
    }
}

#[test]
fn latest_only_take_requires_recent_displayed_preview_and_evicts_in_flight_frames() {
    let now = Instant::now();
    let frame = |i| Frame {
        width: 2,
        height: 2,
        bgra: vec![i; 16],
    };
    let mut slot = Slot::default();
    slot.submit(0, now, frame(1));
    assert!(slot.advance(now).is_err());
    slot.submit(0, now, frame(2));
    assert_eq!(slot.read(now).0.unwrap().bgra[0], 2);
    assert_eq!(slot.dropped, 1);
    let stale = now + FRESH + Duration::from_millis(1);
    assert!(slot.advance(stale).is_err());
    slot.submit(0, now, frame(3));
    assert!(slot.read(stale).0.is_none());
    slot.submit(0, stale, frame(4));
    assert!(slot.read(stale).0.is_some());
    slot.submit(0, stale, frame(5));
    slot.advance(stale).unwrap();
    slot.submit(0, stale, frame(6));
    assert!(slot.read(stale).0.is_none());
    slot.submit(1, stale, frame(7));
    assert_eq!(slot.read(stale).0.unwrap().bgra[0], 7);
    assert_eq!(slot.dropped, 3);
}

// Mock the four NDI calls used by pump. No DLL, sockets or hardware.
#[derive(Default)]
struct Mock {
    sequence: std::collections::VecDeque<i32>,
    data: [u8; 24],
    count: usize,
    freed: usize,
    extra_requests: bool,
    timeouts: Vec<u32>,
    disconnected: bool,
}
impl Mock {
    fn pump(&mut self, sequence: &[i32], slot: &Mutex<Slot>) -> String {
        self.sequence.extend(sequence);
        let connection = Connection {
            raw: std::ptr::from_mut(self).cast(),
            capture,
            release,
            connected,
        };
        connection
            .pump(&AtomicBool::new(false), slot)
            .unwrap_err()
            .to_string()
    }
}
unsafe extern "C" fn connected(raw: abi::Handle) -> i32 {
    i32::from(!unsafe { (*raw.cast::<Mock>()).disconnected })
}
unsafe extern "C" fn release(raw: abi::Handle, _: *const abi::Video) {
    unsafe { (*raw.cast::<Mock>()).freed += 1 };
}
unsafe extern "C" fn capture(
    raw: abi::Handle,
    v: *mut abi::Video,
    a: *mut c_void,
    m: *mut c_void,
    timeout: u32,
) -> i32 {
    let mock = unsafe { &mut *raw.cast::<Mock>() };
    mock.extra_requests |= !a.is_null() || !m.is_null();
    mock.timeouts.push(timeout);
    let kind = mock.sequence.pop_front().unwrap_or(4);
    if matches!(kind, 1 | -1 | -2) {
        mock.count += 1;
        mock.data.fill(mock.count as u8);
        let mut frame = video(&mut mock.data);
        if kind == -1 {
            frame.stride = -1;
        }
        if kind == -2 {
            frame.format = u32::from_le_bytes(*b"BGRA");
        }
        unsafe { v.write(frame) };
        return 1;
    }
    kind
}

#[test]
fn take_flushes_sdk_backlog_and_releases_every_buffer_exactly_once() {
    let slot = Mutex::new(Slot {
        generation: 1,
        ..Default::default()
    });
    let mut mock = Mock::default();
    assert!(
        mock.pump(&[1, 1, 0, 1, 101], &slot)
            .contains("source changed")
    );
    assert_eq!(mock.timeouts, [0, 0, 0, 80, 80]);
    assert_eq!((mock.count, mock.freed), (3, 3));
    assert!(!mock.extra_requests);
    assert_eq!(slot.lock().unwrap().latest.take().unwrap().1.bgra[0], 3);
    let mut overload = Mock::default();
    assert!(overload.pump(&[1; 64], &slot).contains("clear"));
    assert_eq!(overload.freed, 32);
    assert!(slot.lock().unwrap().latest.is_none());
}

#[test]
fn malformed_or_lost_video_stops_the_stream_without_retrying() {
    let slot = Mutex::new(Slot::default());
    let mut bad = Mock::default();
    assert!(bad.pump(&[-1], &slot).contains("line size"));
    assert_eq!(bad.freed, 1);
    assert!(slot.lock().unwrap().latest.is_none());
    let mut changed = Mock::default();
    assert!(changed.pump(&[1, -2], &slot).contains("format changed"));
    assert_eq!(changed.freed, 2);
    let mut lost = Mock {
        disconnected: true,
        ..Default::default()
    };
    assert!(lost.pump(&[1, 1], &slot).contains("disconnected"));
    assert_eq!(lost.timeouts, [80]);
    assert_eq!(lost.freed, 1);
}

#[test]
fn stalled_worker_cannot_leave_the_last_audience_frame_live_indefinitely() {
    let start = Instant::now();
    let mut slot = Slot::default();
    assert!(slot.watch(start, start + Duration::from_secs(9)).is_ok());
    assert!(slot.watch(start, start + Duration::from_secs(11)).is_err());
    let first = start + Duration::from_secs(1);
    slot.submit(
        0,
        first,
        Frame {
            width: 2,
            height: 2,
            bgra: vec![1; 16],
        },
    );
    assert!(slot.read(first).0.is_some());
    slot.advance(first).unwrap();
    // A late preview never resets the on-air watchdog.
    slot.submit(
        0,
        first + Duration::from_secs(2),
        Frame {
            width: 2,
            height: 2,
            bgra: vec![2; 16],
        },
    );
    assert!(slot.watch(start, first + Duration::from_secs(3)).is_err());
}

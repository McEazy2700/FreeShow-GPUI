//! Pixel oracle for the repository's silent 18-frame H.264 fixture.
//! Tolerate YUV conversion and compression differences across native decoders.
use super::Frame;
use anyhow::{Result, ensure};
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    Early,
    Transition,
    Late,
}

pub(super) fn phase(frame: &Frame) -> Result<Phase> {
    ensure!(
        (frame.width, frame.height) == (160, 90) && frame.bgra.len() == 160 * 90 * 4,
        "Invalid decoded fixture dimensions or stride"
    );
    let patch = |x: usize, y: usize, r: usize| {
        let mut sum = [0usize; 4];
        for j in y - r..=y + r {
            for i in x - r..=x + r {
                let offset = (j * 160 + i) * 4;
                for (total, &v) in sum.iter_mut().zip(&frame.bgra[offset..offset + 4]) {
                    *total += v as usize;
                }
            }
        }
        sum.map(|v| (v / (2 * r + 1).pow(2)) as u8)
    };
    // These four 5x5 patches remain red, blue, magenta and cyan in every
    // frame. They also catch a flipped copy, BGRA/RGBA swap or missing alpha.
    for (x, y, expected) in [
        (11, 77, [0, 0, 255, 255]),
        (101, 53, [255, 0, 0, 255]),
        (113, 5, [255, 0, 255, 255]),
        (149, 17, [255, 255, 0, 255]),
    ] {
        let actual = patch(x, y, 2);
        ensure!(
            actual
                .into_iter()
                .zip(expected)
                .all(|(v, e)| v.abs_diff(e) <= 56),
            "Unexpected BGRA patch at ({x},{y}): {actual:?}, expected {expected:?}"
        );
    }
    // This 7x7 patch turns from red/magenta into cyan between frames 4
    // and 6 at 12 fps. It returns to red only after a seek or loop.
    let [_, g, r, _] = patch(139, 52, 3);
    Ok(if g < 120 && r > 128 {
        Phase::Early
    } else if g > 185 && r < 75 {
        Phase::Late
    } else {
        Phase::Transition
    })
}

#[test]
fn fixture_oracle_checks_pixel_order_alpha_motion_and_bounds() {
    let mut frame = Frame {
        width: 160,
        height: 90,
        bgra: vec![0; 160 * 90 * 4],
    };
    let paint = |f: &mut Frame, x: usize, y: usize, c: [u8; 4]| {
        for j in y - 3..=y + 3 {
            for i in x - 3..=x + 3 {
                let offset = (j * 160 + i) * 4;
                f.bgra[offset..offset + 4].copy_from_slice(&c);
            }
        }
    };
    assert!(phase(&frame).is_err());
    for (x, y, c) in [
        (11, 77, [3, 0, 249, 255]),
        (101, 53, [253, 0, 2, 255]),
        (113, 5, [247, 1, 252, 255]),
        (149, 17, [255, 254, 0, 255]),
    ] {
        paint(&mut frame, x, y, c);
    }
    for (color, expected) in [
        ([60, 0, 255, 255], Phase::Early),
        ([80, 150, 100, 255], Phase::Transition),
        ([255, 255, 0, 255], Phase::Late),
    ] {
        paint(&mut frame, 139, 52, color);
        assert_eq!(phase(&frame).unwrap(), expected);
    }
    for bad in [[255, 0, 0, 255], [0, 0, 255, 0]] {
        paint(&mut frame, 11, 77, bad);
        assert!(phase(&frame).is_err());
    }
    paint(&mut frame, 11, 77, [0, 0, 255, 255]);
    frame.bgra.pop();
    assert!(phase(&frame).is_err());
}

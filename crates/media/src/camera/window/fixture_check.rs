//! Check the WGC fixture colors on every platform, even without a GPU.
use crate::Frame;
use anyhow::{Result, ensure};

pub(super) fn pattern(frame: &Frame, covered: bool) -> Result<bool> {
    let [w, h] = [frame.width as usize, frame.height as usize];
    ensure!(
        (32..=1920).contains(&w) && (32..=1080).contains(&h) && frame.bgra.len() == w * h * 4,
        "Invalid WGC frame dimensions"
    );
    // BGRA color expectations are independent of the GDI COLORREF values.
    let red = [0, 0, 255];
    let green = [0, 255, 0];
    let blue = [255, 0, 0];
    let yellow = [0, 255, 255];
    let expected = if covered {
        [yellow, blue, green, red]
    } else {
        [red, green, blue, yellow]
    };
    let mut matches = true;
    for (i, color) in expected.into_iter().enumerate() {
        let x = (1 + 2 * (i % 2)) * w / 4;
        let y = (1 + 2 * (i / 2)) * h / 4;
        for row in y - 2..=y + 2 {
            for col in x - 2..=x + 2 {
                let pos = 4 * (row * w + col);
                let pixel = &frame.bgra[pos..pos + 4];
                ensure!(pixel[3] == 255, "Capture must be opaque");
                ensure!(
                    !(pixel[0] > 190 && pixel[1] < 65 && pixel[2] > 190),
                    "Occluding window appeared in the source"
                );
                matches &= pixel
                    .iter()
                    .zip(color)
                    .all(|(actual, want)| actual.abs_diff(want) <= 28);
            }
        }
    }
    Ok(matches)
}

#[test]
fn wgc_fixture_detects_stale_occluded_scrambled_and_truncated_images() {
    let mut f = Frame {
        width: 80,
        height: 64,
        bgra: Vec::new(),
    };
    let palette = [
        [0, 0, 255, 255],
        [0, 255, 0, 255],
        [255, 0, 0, 255],
        [0, 255, 255, 255],
    ];
    for y in 0..64 {
        for x in 0..80 {
            f.bgra.extend_from_slice(&palette[(y / 32) * 2 + x / 40]);
        }
    }
    assert!(pattern(&f, false).unwrap());
    assert!(!pattern(&f, true).unwrap());
    for px in f.bgra.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    assert!(!pattern(&f, false).unwrap());
    let mut rotated = Vec::new();
    for pixel in f.bgra.chunks_exact(4).rev() {
        rotated.extend_from_slice(&[pixel[2], pixel[1], pixel[0], pixel[3]]);
    }
    f.bgra = rotated;
    assert!(pattern(&f, true).unwrap());
    let hidden = (16 * 80 + 20) * 4;
    f.bgra[hidden..hidden + 4].copy_from_slice(&[255, 0, 255, 255]);
    assert!(pattern(&f, true).is_err());
    f.bgra.truncate(17);
    assert!(pattern(&f, false).is_err());
}

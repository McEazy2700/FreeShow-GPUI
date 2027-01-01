//! WinRT can complete a paused seek before it has a decoded surface.
//! Keep the existing two-second copy retry window for empty readbacks too.
use super::Frame;
use anyhow::{Result, ensure};
use std::time::Duration;

pub(super) fn written(frame: &Frame) -> bool {
    // Inspect the complete packed frame, including alpha. Opaque black
    // is valid, as are frames with large empty borders and sparse content.
    frame.bgra.iter().any(|&byte| byte != 0)
}

pub(super) fn after_seek(copy: Result<Frame>, elapsed: Duration) -> Result<Option<Frame>> {
    let checked = copy.and_then(|frame| {
        ensure!(
            written(&frame),
            "WinRT did not provide decoded pixels after the seek"
        );
        Ok(frame)
    });
    match checked {
        Ok(frame) => Ok(Some(frame)),
        Err(_) if elapsed < Duration::from_secs(2) => Ok(None),
        Err(error) => Err(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn frame(bgra: [u8; 8]) -> Result<Frame> {
        Ok(Frame {
            width: 2,
            height: 1,
            bgra: bgra.to_vec(),
        })
    }

    #[test]
    fn paused_probe_retries_unwritten_pixels_and_accepts_opaque_black() {
        let elapsed = Duration::from_millis(150);
        assert!(
            after_seek(Err(anyhow::anyhow!("No sample")), elapsed)
                .unwrap()
                .is_none()
        );
        assert!(after_seek(frame([0; 8]), elapsed).unwrap().is_none());
        let black = [0, 0, 0, 255, 0, 0, 0, 255];
        assert_eq!(
            after_seek(frame(black), elapsed).unwrap().unwrap().bgra,
            black
        );
        let sparse = [0, 0, 0, 0, 1, 0, 0, 1];
        assert_eq!(
            after_seek(frame(sparse), elapsed).unwrap().unwrap().bgra,
            sparse
        );
    }

    #[test]
    fn persistent_empty_readbacks_fail_instead_of_publishing_a_blank() {
        assert!(after_seek(frame([0; 8]), Duration::from_secs(2)).is_err());
    }
}

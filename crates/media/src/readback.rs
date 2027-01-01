//! WinRT can complete a paused seek before it has a decoded surface.
//! Keep the existing two-second copy retry window for empty readbacks too.
use super::Frame;
use anyhow::{Result, ensure};
use std::time::{Duration, Instant};

// Some WinRT decoders never replace the current sample after a paused
// seek, even when the requested position is reported and the copy succeeds.
// Repositioning within the *same* sample can be a no-op. Briefly request a
// distinct position without ever calling Play or publishing its pixels.
// Restore the exact requested clock before probing or resuming playback.
#[derive(Clone, Copy)]
pub(super) struct Seek {
    pub target: u64,
    pub started: Instant,
    pub priming: bool,
    issued: Instant,
}
impl Seek {
    pub fn new(target: u64, now: Instant) -> Self {
        Self {
            target,
            started: now,
            priming: false,
            issued: now,
        }
    }

    pub fn retry(self, now: Instant, duration: u64) -> Option<(Self, u64)> {
        if self.priming
            || now.duration_since(self.issued) < Duration::from_millis(250)
            || now.duration_since(self.started) >= Duration::from_millis(1500)
            || duration <= self.target
        {
            return None;
        }
        let adjacent = if self.target >= 250 {
            self.target - 250
        } else {
            (self.target + 250).min(duration - 1)
        };
        if self.target.abs_diff(adjacent) <= 100 {
            return None;
        }
        Some((
            Self {
                issued: now,
                priming: true,
                ..self
            },
            adjacent,
        ))
    }

    pub fn restore(self, now: Instant, completed: bool) -> Option<Self> {
        let interval = if completed { 80 } else { 300 };
        if self.priming && now.duration_since(self.issued) >= Duration::from_millis(interval) {
            Some(Self {
                issued: now,
                priming: false,
                ..self
            })
        } else {
            None
        }
    }

    pub fn can_probe(self, now: Instant, completed: bool, event: bool) -> bool {
        if self.priming {
            return false;
        }
        let since = now.duration_since(self.issued);
        // The clock alone may jump before the decoder is ready. Also handle a
        // no-op seek which never produces SeekCompleted.
        (completed || since >= Duration::from_millis(750))
            && ((event && self.issued == self.started) || since >= Duration::from_millis(100))
    }
}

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
    #[test]
    fn recover_paused_sample_privately_at_the_exact_target_and_bound_retries() {
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        for (target, adjacent) in [(0, 250), (167, 417), (1000, 750), (1499, 1249)] {
            let initial = Seek::new(target, start);
            assert!(initial.retry(at(249), 1500).is_none());
            let (prime, next) = initial.retry(at(250), 1500).unwrap();
            assert_eq!(next, adjacent);
            assert!(!prime.can_probe(at(400), true, true));
            assert!(prime.restore(at(329), true).is_none());
            assert!(prime.restore(at(500), false).is_none());
            assert!(prime.restore(at(550), false).is_some());
            let restored = prime.restore(at(330), true).unwrap();
            assert_eq!(restored.target, target);
            assert_eq!(restored.started, start);
            assert!(!restored.can_probe(at(420), true, true));
            assert!(restored.can_probe(at(430), true, false));
            assert!(restored.retry(at(1500), 1500).is_none());
        }
        assert!(Seek::new(0, start).retry(at(500), 0).is_none());
        assert!(Seek::new(55, start).retry(at(500), 80).is_none());
    }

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

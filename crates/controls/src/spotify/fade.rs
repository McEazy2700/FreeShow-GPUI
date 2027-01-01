use anyhow::{Result, ensure};
use std::time::Duration;

pub(super) trait Mixer {
    fn read(&self) -> Result<f32>;
    fn write(&self, volume: f32) -> Result<()>;
}
struct Restore<'a> {
    mixer: &'a dyn Mixer,
    initial: f32,
    last: f32,
}
impl Restore<'_> {
    fn set(&mut self, volume: f32) -> Result<()> {
        ensure!(
            (self.last - self.mixer.read()?).abs() < 0.0001,
            "Volume changed elsewhere. Kept the new level"
        );
        self.mixer.write(volume)?;
        self.last = volume;
        Ok(())
    }
    fn restore(&mut self) -> Result<()> {
        if self.last == self.initial {
            return Ok(());
        }
        self.set(self.initial)
    }
}
impl Drop for Restore<'_> {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

pub(super) fn run(
    mixer: &dyn Mixer,
    mut wait: impl FnMut(Duration) -> Result<()>,
    pause: impl FnOnce() -> Result<()>,
) -> Result<()> {
    let initial = mixer.read()?;
    ensure!((0.0..=1.0).contains(&initial), "Invalid Spotify volume");
    let mut volume = Restore {
        mixer,
        initial,
        last: initial,
    };
    let result = (|| {
        if initial > 0.0 {
            for level in (0..60).rev() {
                wait(Duration::from_millis(50))?;
                volume.set(initial * (level as f32 / 60.0))?;
            }
        }
        pause()?;
        wait(Duration::from_millis(500))
    })();
    volume.restore()?;
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    struct Test(RefCell<Vec<f32>>);
    impl Mixer for Test {
        fn read(&self) -> Result<f32> {
            Ok(*self.0.borrow().last().unwrap())
        }
        fn write(&self, volume: f32) -> Result<()> {
            self.0.borrow_mut().push(volume);
            Ok(())
        }
    }
    #[test]
    fn linear_fade_then_restore_even_if_pause_fails() {
        for success in [true, false] {
            let m = Test(RefCell::new(vec![0.8]));
            let mut elapsed = Duration::ZERO;
            let result = run(
                &m,
                |t| {
                    elapsed += t;
                    Ok(())
                },
                || {
                    assert_eq!(m.read()?, 0.);
                    ensure!(success, "Denied");
                    Ok(())
                },
            );
            assert_eq!(result.is_ok(), success);
            assert_eq!(elapsed.as_millis(), if success { 3500 } else { 3000 });
            let a = m.0.borrow();
            assert_eq!(a.len(), 62);
            assert!(a[..61].windows(2).all(|v| v[0] > v[1]));
            assert_eq!(a[30], 0.4);
            assert_eq!(a[61], 0.8);
        }
    }
    #[test]
    fn invalid_levels_never_change_playback_and_zero_stays_silent() {
        for level in [f32::NAN, -1.0, 1.1] {
            let m = Test(RefCell::new(vec![level]));
            assert!(run(&m, |_| panic!("must not ramp"), || panic!("must not pause")).is_err());
            assert_eq!(m.0.borrow().len(), 1);
        }
        let m = Test(RefCell::new(vec![0.]));
        let mut paused = false;
        run(
            &m,
            |duration| {
                assert_eq!(duration.as_millis(), 500);
                Ok(())
            },
            || {
                paused = true;
                Ok(())
            },
        )
        .unwrap();
        assert!(paused);
        assert_eq!(&*m.0.borrow(), &[0.]);
    }
    #[test]
    fn mixer_write_error_attempts_immediate_restore() {
        struct Failing(Test);
        impl Mixer for Failing {
            fn read(&self) -> Result<f32> {
                self.0.read()
            }
            fn write(&self, v: f32) -> Result<()> {
                ensure!(v > 0.6, "Mixer refused a lower level");
                self.0.write(v)
            }
        }
        let m = Failing(Test(RefCell::new(vec![0.75])));
        assert!(run(&m, |_| Ok(()), || panic!("must not pause")).is_err());
        assert!(m.0.0.borrow().len() > 2);
        assert_eq!(m.read().unwrap(), 0.75);
    }
    #[test]
    fn cancellation_restores_but_external_changes_win() {
        for external in [true, false] {
            let m = Test(RefCell::new(vec![0.5]));
            let result = run(
                &m,
                |_| {
                    if m.0.borrow().len() == 10 {
                        ensure!(external, "Cancelled");
                        m.write(0.25)?;
                    }
                    Ok(())
                },
                || panic!("must not pause"),
            );
            assert!(result.is_err());
            assert_eq!(m.read().unwrap(), if external { 0.25 } else { 0.5 });
        }
    }
}

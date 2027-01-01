//! Display choice only. Timers, timestamps, ISO records, exported reports,
//! custom date tokens and operator-entered HH:MM values retain their syntax.
use crate::{home, profiles, show::save};
use anyhow::{Context, Result};
use std::{
    io::Read,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

static TWENTY_FOUR: AtomicBool = AtomicBool::new(true);

pub(crate) fn current() -> bool {
    TWENTY_FOUR.load(Ordering::Relaxed)
}
pub(crate) fn pattern(seconds: bool) -> &'static str {
    format_for(current(), seconds)
}
fn format_for(h24: bool, seconds: bool) -> &'static str {
    match (h24, seconds) {
        (true, false) => "%H:%M",
        (true, true) => "%H:%M:%S",
        (false, false) => "%-I:%M %p",
        (false, true) => "%-I:%M:%S %p",
    }
}
pub(crate) fn date_pattern() -> &'static str {
    if current() {
        "%Y-%m-%d %H:%M"
    } else {
        "%Y-%m-%d %-I:%M %p"
    }
}

fn read(root: &Path) -> Option<bool> {
    let file = profiles::read_preference(&root.join("clock.txt")).ok()??;
    let mut text = String::new();
    if file.take(9).read_to_string(&mut text).ok()? > 8 {
        return None;
    }
    match text.trim() {
        "24" => Some(true),
        "12" => Some(false),
        _ => None,
    }
}
pub(super) fn init() {
    TWENTY_FOUR.store(read(&home()).unwrap_or(true), Ordering::Relaxed);
}
fn write(root: &Path, h24: bool) -> Result<()> {
    let p = root.join("clock.txt");
    profiles::read_preference(&p)?;
    save(&p, if h24 { b"24" } else { b"12" }).context("Could not save clock preference")
}
pub(super) fn set(h24: bool) -> Result<()> {
    write(&home(), h24)?;
    TWENTY_FOUR.store(h24, Ordering::Relaxed);
    Ok(())
}

#[cfg(windows)]
pub(super) fn system() -> bool {
    // LOCALE_ITIME returns the signed-in user's actual hour preference,
    // including a customized setting that differs from the region default.
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocaleInfoEx(locale: *const u16, kind: u32, buf: *mut u16, count: i32) -> i32;
    }
    let mut value = [0u16; 4];
    // SAFETY: null requests LOCALE_NAME_USER_DEFAULT. The mutable buffer is
    // valid for the supplied number of UTF-16 code units for this call.
    let n = unsafe {
        GetLocaleInfoEx(
            std::ptr::null(),
            0x23,
            value.as_mut_ptr(),
            value.len() as i32,
        )
    };
    if n >= 2 && matches!(value[0], 48 | 49) {
        return value[0] == 49;
    }
    true
}

#[cfg(not(windows))]
pub(super) fn system() -> bool {
    let locale = ["LC_ALL", "LC_TIME", "LANG"]
        .into_iter()
        .find_map(|k| std::env::var(k).ok().filter(|s| !s.is_empty()));
    default_for(locale.as_deref().unwrap_or("C"))
}

#[cfg(any(not(windows), test))]
fn default_for(value: &str) -> bool {
    let tag = value.split(['.', '@']).next().unwrap_or_default();
    let region = tag
        .rsplit(['-', '_'])
        .next()
        .unwrap_or_default()
        .to_ascii_uppercase();
    !matches!(
        region.as_str(),
        "C" | "POSIX"
            | "EN"
            | "US"
            | "AU"
            | "CA"
            | "IN"
            | "PH"
            | "PK"
            | "NZ"
            | "EG"
            | "BD"
            | "SA"
            | "CO"
            | "MX"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn clock_is_consistent_across_midnight_noon_seconds_and_minutes() {
        for (hour, want) in [
            (0, "12:04:07 AM"),
            (11, "11:04:07 AM"),
            (12, "12:04:07 PM"),
            (13, "1:04:07 PM"),
            (23, "11:04:07 PM"),
        ] {
            let t = chrono::NaiveTime::from_hms_opt(hour, 4, 7).unwrap();
            assert_eq!(t.format(format_for(false, true)).to_string(), want);
            assert_eq!(
                t.format(format_for(false, false)).to_string(),
                want.replace(":07", "")
            );
            assert_eq!(
                t.format(format_for(true, false)).to_string(),
                format!("{hour:02}:04")
            );
        }
    }
    #[test]
    fn clock_is_profile_local_and_reads_only_valid_preferences() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a");
        let b = d.path().join("b");
        assert_eq!(read(&a), None);
        write(&a, true).unwrap();
        write(&b, false).unwrap();
        assert_eq!(read(&a), Some(true));
        assert_eq!(read(&b), Some(false));
        for s in ["unknown", "12                 suffix", "24 24"] {
            std::fs::write(a.join("clock.txt"), s).unwrap();
            assert_eq!(read(&a), None);
        }
        for (locale, expected) in [
            ("C.UTF-8", false),
            ("en_US", false),
            ("en-GB", true),
            ("nb_NO.UTF-8", true),
        ] {
            assert_eq!(default_for(locale), expected);
        }
    }
    #[cfg(unix)]
    #[test]
    fn preference_links_do_not_redirect_local_storage() {
        let d = tempfile::tempdir().unwrap();
        let original = d.path().join("original");
        std::fs::write(&original, b"24").unwrap();
        std::os::unix::fs::symlink(&original, d.path().join("clock.txt")).unwrap();
        assert_eq!(read(d.path()), None);
        assert!(write(d.path(), false).is_err());
        assert_eq!(std::fs::read(&original).unwrap(), b"24");
    }
}

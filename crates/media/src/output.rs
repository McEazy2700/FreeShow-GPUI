//! Device IDs come from the platform, never a project or a media URI.
//! A missing pin is a routing failure, never permission to use other speakers.
use anyhow::{Result, ensure};
use std::{
    collections::BTreeSet,
    fmt,
    sync::atomic::{AtomicBool, Ordering},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Endpoint {
    id: String,
    name: String,
}
impl Endpoint {
    pub fn new(id: String, name: String) -> Result<Self> {
        let valid =
            |v: &str, n| !v.trim().is_empty() && v.len() <= n && !v.chars().any(char::is_control);
        ensure!(
            valid(&id, 4096) && valid(&name, 512),
            "Invalid audio output details"
        );
        Ok(Self { id, name })
    }
    pub fn id(&self) -> &str {
        &self.id
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    pub(super) fn failure(&self, reason: &str) -> OutputUnavailable {
        OutputUnavailable(format!(
            "Audio output “{}” {reason}. Check Settings → Audio outputs.",
            self.name
        ))
    }
}

#[derive(Clone, Debug)]
pub struct OutputUnavailable(String);
impl fmt::Display for OutputUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for OutputUnavailable {}

/// Blocking one-shot scan. Call only on a background worker. Neither the UI
/// nor an imported show can directly construct platform playback elements.
pub fn outputs() -> Result<Vec<Endpoint>> {
    Ok(distinct(super::platform::outputs()?))
}

fn distinct(mut devices: Vec<Endpoint>) -> Vec<Endpoint> {
    let mut ids = BTreeSet::new();
    let mut ambiguous = BTreeSet::new();
    for device in &devices {
        if !ids.insert(device.id.clone()) {
            ambiguous.insert(device.id.clone());
        }
    }
    devices.retain(|d| !ambiguous.contains(d.id()));
    devices.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
    devices
}

pub(super) fn resolve<T>(pin: &Endpoint, list: Result<Vec<(Endpoint, T)>>) -> Result<T> {
    let mut matches = list
        .map_err(|_| pin.failure("could not be enumerated"))?
        .into_iter()
        .filter(|(device, _)| device.id == pin.id);
    let (_, device) = matches
        .next()
        .ok_or_else(|| pin.failure("is missing or disabled"))?;
    if matches.next().is_some() {
        return Err(pin.failure("has an ambiguous identifier").into());
    }
    Ok(device)
}

/// Stop may win the race with slow device enumeration or media setup.
pub(super) fn before_play(cancelled: &AtomicBool) -> Result<()> {
    ensure!(!cancelled.load(Ordering::Acquire), "Playback cancelled");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn device(id: &str, name: &str) -> Endpoint {
        Endpoint::new(id.into(), name.into()).unwrap()
    }
    #[test]
    fn same_labels_do_not_redirect_playback_and_renames_keep_identity() {
        let pin = device("2", "Speakers");
        let list = vec![(device("1", "Speakers"), 1), (device("2", "Renamed"), 2)];
        assert_eq!(resolve(&pin, Ok(list)).unwrap(), 2);
        let e = resolve(&pin, Ok(vec![(device("3", "Speakers"), 3)])).unwrap_err();
        assert!(e.is::<OutputUnavailable>());
        assert!(e.to_string().contains("Speakers"));
    }
    #[test]
    fn duplicate_ids_and_failed_scans_are_not_a_default_route() {
        let pin = device("2", "Speakers");
        let list = vec![
            pin.clone(),
            device("2", "Different"),
            device("3", "Speakers"),
        ];
        assert_eq!(distinct(list), vec![device("3", "Speakers")]);
        let ambiguous = vec![(pin.clone(), 1), (pin.clone(), 2)];
        assert!(resolve(&pin, Ok(ambiguous)).is_err());
        assert!(
            resolve::<()>(&pin, Err(anyhow::anyhow!("scan unavailable")))
                .unwrap_err()
                .is::<OutputUnavailable>()
        );
    }
    #[test]
    fn reject_malformed_saved_devices_and_cancel_before_play() {
        for id in ["", " ", "abc\0def", "\nroom", &"A".repeat(4097)] {
            assert!(Endpoint::new(id.into(), "Room".into()).is_err());
        }
        assert!(Endpoint::new("1".into(), "A".repeat(513)).is_err());
        let flag = AtomicBool::new(false);
        before_play(&flag).unwrap();
        flag.store(true, Ordering::Release);
        assert!(before_play(&flag).is_err());
    }
}

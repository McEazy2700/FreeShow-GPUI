use super::{Action, LIMIT, Panel, Routes};
use freeshow_media::Endpoint;

fn endpoint(id: &str) -> Endpoint {
    Endpoint::new(id.into(), "Room".into()).unwrap()
}

#[test]
fn independent_sources_survive_restart_and_default_updates_only_one() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("outputs.json");
    let mut panel = Panel::load(&path);
    assert_eq!(panel.audio().unwrap(), None);
    let list: Vec<_> = ["front", "rear", "a", "b"].map(endpoint).to_vec();
    panel.finish(Ok(list.clone()));
    for (i, pin) in list.iter().enumerate() {
        panel.apply(Action::Target(i), false, &path).unwrap();
        panel
            .apply(Action::Assign(i, Some(pin.clone())), false, &path)
            .unwrap();
    }
    assert_ne!(panel.caption(0).0, panel.caption(1).0);
    let mut loaded = Panel::load(&path);
    assert_eq!(loaded.audio().unwrap(), Some(endpoint("front")));
    assert_eq!(loaded.video().unwrap(), Some(endpoint("rear")));
    assert_eq!(loaded.deck(0).unwrap(), Some(endpoint("a")));
    assert_eq!(loaded.deck(1).unwrap(), Some(endpoint("b")));
    assert!(loaded.deck(2).is_err());
    loaded.apply(Action::Assign(0, None), false, &path).unwrap();
    assert_eq!(Panel::load(&path).audio().unwrap(), None);
    assert_eq!(Panel::load(&path).video().unwrap(), Some(endpoint("rear")));
}

#[test]
fn missing_outputs_do_not_follow_identically_named_replacements() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("outputs.json");
    let mut panel = Panel::default();
    let device = endpoint("primary");
    panel.finish(Ok(vec![device.clone()]));
    let assign = Action::Assign(0, Some(device.clone()));
    panel.apply(assign.clone(), false, &path).unwrap();
    let snapshot = panel.audio().unwrap();
    panel.finish(Ok(vec![endpoint("replacement")]));
    assert!(panel.caption(0).1);
    assert!(panel.apply(assign, false, &path).is_err());
    assert_eq!(panel.audio().unwrap(), snapshot);
    assert!(panel.apply(Action::Assign(0, None), true, &path).is_err());
    panel.apply(Action::Assign(0, None), false, &path).unwrap();
    assert_eq!(snapshot, Some(device));
}

#[test]
fn corrupt_data_requires_explicit_reset_and_write_failure_is_atomic() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("outputs.json");
    std::fs::write(&path, br#"{"version":1,"audio":{"id":null}}"#).unwrap();
    assert!(Routes::decode(&vec![b' '; LIMIT + 1]).is_err());
    let mut panel = Panel::load(&path);
    assert!(panel.video().is_err());
    panel.apply(Action::Reset, false, &path).unwrap();
    assert!(panel.audio().is_err());
    panel.apply(Action::Reset, false, &path).unwrap();
    assert_eq!(panel.audio().unwrap(), None);
    let device = endpoint("a");
    panel.finish(Ok(vec![device.clone()]));
    assert!(
        panel
            .apply(Action::Assign(0, Some(device)), false, temp.path())
            .is_err()
    );
    assert_eq!(panel.audio().unwrap(), None);
}

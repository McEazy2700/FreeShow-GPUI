use super::*;
use std::{fs, sync::Arc};

fn verse(rules: &Rules) -> &Group {
    rules.groups.iter().find(|g| g.id == "verse").unwrap()
}

#[test]
fn upstream_defaults_and_shortcut_validation() {
    let rules = Rules::default();
    rules.check().unwrap();
    assert!(rules.numbers && !rules.preview);
    assert_eq!(
        rules
            .groups
            .iter()
            .map(|g| g.id.as_str())
            .collect::<Vec<_>>(),
        [
            "break",
            "bridge",
            "chorus",
            "intro",
            "outro",
            "pre_chorus",
            "tag",
            "verse"
        ]
    );
    assert_eq!(
        rules
            .groups
            .iter()
            .filter_map(|g| g.shortcut)
            .collect::<String>(),
        "BCV"
    );
    assert_eq!(verse(&rules).rgb(), 0x5825f5);
    assert_eq!(shortcut(" é ").unwrap(), Some('É'));
    assert_eq!(shortcut("").unwrap(), None);
    for key in ["VV", "1", "!", "Ctrl+X", "ß"] {
        assert!(shortcut(key).is_err());
    }
    let mut invalid = rules.clone();
    invalid.groups[0].shortcut = Some('C');
    assert!(invalid.check().is_err());
    for bad in ["", ".", "#1", "[page]", "one\ntwo", " verse ", "vErSe"] {
        invalid = rules.clone();
        invalid.groups[0].name = Some(bad.into());
        assert!(invalid.check().is_err(), "{bad}");
    }
    invalid = rules.clone();
    invalid.groups[0].color = "#ff00gg".into();
    assert!(invalid.check().is_err());
}

#[test]
fn persisted_order_name_template_and_switches_are_profile_local() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("profile-a").join("groups.json");
    let mut settings = State::from_path(&path);
    let mut rules = settings.rules.clone();
    rules.reorder(0, true).unwrap();
    rules.reorder(2, false).unwrap();
    assert!(rules.reorder(usize::MAX, true).is_err());
    assert!(rules.reorder(0, false).is_err());
    rules.groups[0].name = Some("Connect".into());
    rules.groups[0].color = "#abcd21".into();
    rules.groups[0].template = Some("unit-theme".into());
    rules.numbers = false;
    rules.preview = true;
    rules.groups.remove(6);
    settings.publish(&path, rules.clone()).unwrap();
    assert_eq!(State::from_path(&path).rules, rules);
    assert_eq!(
        State::from_path(&temp.path().join("profile-b/groups.json")).rules,
        Rules::default()
    );
    let mut invalid = rules.clone();
    invalid.groups.push(invalid.groups[0].clone());
    assert!(settings.publish(&path, invalid).is_err());
    assert_eq!(settings.rules, rules);
    assert_eq!(State::from_path(&path).rules, rules);
}

#[test]
fn malformed_oversized_and_externally_updated_files_are_not_replaced() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("groups.json");
    let mut settings = State::from_path(&path);
    fs::write(&path, serde_json::to_vec(&Rules::default()).unwrap()).unwrap();
    assert!(settings.publish(&path, Rules::default()).is_err());
    for bytes in [b"{".to_vec(), vec![b' '; MAX_BYTES as usize + 1]] {
        fs::write(&path, &bytes).unwrap();
        let mut invalid = State::from_path(&path);
        assert!(invalid.error.is_some());
        assert!(invalid.publish(&path, Rules::default()).is_err());
        assert_eq!(fs::read(&path).unwrap(), bytes);
    }
}

#[test]
fn linked_repeats_children_numbering_and_reversible_shortcut_navigation() {
    let mut rules = Rules::default();
    let mut show = Show::new("Synthetic", &[("Intro", "Start"), ("Other", "Child")]);
    let child = show.order().pop().unwrap()["id"].clone();
    let first = verse(&rules).append(&mut show).unwrap();
    show.data["slides"][&first]["children"] = json!([child]);
    verse(&rules).append(&mut show).unwrap();
    show.order().push(json!({"id":first}));
    show.compile().unwrap();
    let show = Arc::new(show);
    let data = show.data.clone();
    let index = index::Index::new(&show, &rules);
    let labels: Vec<_> = (0..show.cues.len())
        .map(|i| index.caption(&show, i, true).0)
        .collect();
    assert_eq!(
        labels,
        [
            "Intro",
            "Verse 1 (1)",
            "Verse 1 (1)",
            "Verse 2",
            "Verse 1 (2)",
            "Verse 1 (2)"
        ]
    );
    assert_eq!(index.caption(&show, 2, true).2, None);
    assert_eq!(index.target('v', None, false), Some(1));
    assert_eq!(index.target('v', Some(2), false), Some(3));
    assert_eq!(index.target('v', Some(3), false), Some(4));
    assert_eq!(index.target('v', Some(4), false), Some(1));
    assert_eq!(index.target('v', Some(1), true), Some(4));
    assert_eq!(index.target('v', Some(3), true), Some(1));
    rules.numbers = false;
    let g = rules.groups.last_mut().unwrap();
    g.name = Some("Custom".into());
    g.color = "#ff5462".into();
    let index = index::Index::new(&show, &rules);
    assert_eq!(
        index.caption(&show, 1, false),
        ("Custom".into(), 0xff5462, Some('V'))
    );
    rules.groups.pop();
    let index = index::Index::new(&show, &rules);
    assert_eq!(index.caption(&show, 1, false).0, "Verse");
    assert_eq!(index.target('v', None, false), None);
    assert_eq!(show.data, data);
}

#[test]
fn disabled_targets_are_skipped_and_slide_keys_win() {
    let rules = Rules::default();
    let mut show = Show::new("Synthetic", &[("Intro", "Start")]);
    verse(&rules).append(&mut show).unwrap();
    verse(&rules).append(&mut show).unwrap();
    show.order()[1]["disabled"] = json!(true);
    show.compile().unwrap();
    assert_eq!(
        index::Index::new(&Arc::new(show.clone()), &rules).target('v', None, false),
        Some(2)
    );
    show.order()[0]["actions"] = json!({"slide_shortcut":{"key":"V"}});
    show.compile().unwrap();
    assert_eq!(
        index::Index::new(&Arc::new(show), &rules).target('v', None, false),
        None
    );
}

#[test]
fn new_quick_groups_receive_ids_and_colors_without_rewriting_existing_slides() {
    let mut rules = Rules::default();
    rules.groups[0].name = Some("Opening".into());
    let old = Show::new("Synthetic", &[("Opening", "Existing")]);
    let current = &old.cues[0].id;
    let mut show = old.clone();
    show.append("Opening", "New");
    show.compile().unwrap();
    rules.localized().bind_new(&mut show, Some(&old)).unwrap();
    assert_eq!(show.data["slides"][current], old.data["slides"][current]);
    assert_eq!(
        show.data["slides"][&show.cues[1].id]["globalGroup"],
        "break"
    );
    assert_eq!(show.cues[1].accent, 0xf5255e);
    let layout = show.layout().to_owned();
    show.data["layouts"][layout]["locked"] = json!(true);
    let before = show.data.clone();
    assert!(verse(&rules).append(&mut show).is_err());
    assert_eq!(show.data, before);
}

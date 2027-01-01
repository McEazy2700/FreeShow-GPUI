use super::{Act, Control, Form, labels, locale};

#[test]
fn setup_covers_every_local_pack() {
    let mut language_names = std::collections::HashSet::new();
    for (i, (code, _)) in locale::choices().iter().enumerate() {
        let pack = labels(i);
        assert!(pack.iter().all(|s| !s.trim().is_empty()), "{code}");
        language_names.insert(pack[4].to_owned());
    }
    assert!(language_names.len() > 10);
    assert_eq!(labels(0)[0], "Welcome to FreeShow");
}

#[test]
fn initial_enter_and_keyboard_setup_do_not_forward_destructive_keys() {
    let mut f = Form::new(true);
    assert!(matches!(
        f.key("enter", false),
        Some(Act::Press(Control::Start))
    ));
    assert!(f.key("delete", false).is_none());
    f.key("tab", false);
    assert_eq!(f.focus, Control::Language);
    f.key("tab", false);
    assert_eq!(f.focus, Control::Clock);
    assert!(matches!(
        f.key("space", false),
        Some(Act::Press(Control::Clock))
    ));
    f.key("escape", false);
    assert_eq!(f.focus, Control::Start);
    f.key("tab", true);
    assert_eq!(f.focus, Control::Restore);
}

#[test]
fn picker_wraps_and_escape_dismisses_child_before_dialog() {
    let mut f = Form::new(false);
    f.focus = Control::Language;
    f.focus_language(0);
    assert!(f.key("up", false).is_none());
    assert_eq!(f.picker, Some(locale::choices().len() - 1));
    assert!(f.key("down", false).is_none());
    assert!(matches!(f.key("enter", false), Some(Act::Choose(0))));
    assert!(f.key("escape", false).is_none());
    assert!(f.picker.is_none());
    assert!(matches!(f.key("escape", false), Some(Act::Cancel)));
}

#[test]
fn profile_management_requires_a_second_explicit_action() {
    let mut f = Form::new(true);
    f.focus = Control::Location;
    assert!(matches!(
        f.key("space", false),
        Some(Act::Press(Control::Location))
    ));
    f.location = true;
    assert!(matches!(f.key("enter", false), Some(Act::Profiles)));
    f.key("escape", false);
    assert!(!f.location);
}

#[test]
fn imported_format_and_date_only_are_independent_of_profile() {
    use crate::widget::Widget;
    use serde_json::json;
    for (clock, pattern, automatic) in [
        (json!({}), "", Some(false)),
        (json!({"seconds":true}), "", Some(true)),
        (
            json!({"dateFormat":"YYYY", "seconds":true}),
            "%Y ",
            Some(true),
        ),
        (json!({"dateFormat":"YYYY", "showTime":false}), "%Y", None),
        (
            json!({"type":"custom","customFormat":"hh:mm a"}),
            "%I:%M %P",
            None,
        ),
        (json!({"timeFormat":12}), "%-I:%M %p", None),
        (json!({"timeFormat":"24","seconds":true}), "%H:%M:%S", None),
    ] {
        let item = Widget::read(&json!({"type":"clock","clock":clock})).unwrap();
        let Widget::Clock(fmt, _, follow) = item.as_ref() else {
            panic!("Unexpected clock {item:?}");
        };
        assert_eq!(fmt, pattern);
        assert_eq!(*follow, automatic);
    }
}
